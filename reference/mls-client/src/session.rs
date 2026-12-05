//! A participant bound to one relay: optimistic epoch concurrency and in-order envelope reading.

use std::collections::HashSet;

use sha2::{Digest, Sha256};

use crate::engine::{ClientError, Incoming, Member, PendingCommit, Suite};
use crate::relay::{CommitReceipt, RelayClient};

/// Maximum envelopes requested per relay page (the relay HTTP maximum is 200).
pub const PAGE_LIMIT: usize = 200;

/// The outcome of one relay envelope read by [`Session::sync`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    /// Relay sequence number.
    pub seq: u64,
    /// Relay envelope kind.
    pub kind: String,
    /// Verified result, or why MLS rejected the envelope. A rejection does not stop the read.
    pub outcome: Result<Incoming, ClientError>,
}

/// One participant connected to one relay.
pub struct Session {
    member: Member,
    relay: RelayClient,
    group_id: Option<String>,
    cursor: u64,
    welcome_cursor: u64,
    own_seqs: HashSet<u64>,
}

impl Session {
    /// Bind `member` to `relay`.
    pub fn new(member: Member, relay: RelayClient) -> Self {
        Self {
            member,
            relay,
            group_id: None,
            cursor: 0,
            welcome_cursor: 0,
            own_seqs: HashSet::new(),
        }
    }

    /// The local MLS member.
    pub fn member(&self) -> &Member {
        &self.member
    }

    /// Mutable access to the local MLS member (for adversarial tests and custom flows).
    pub fn member_mut(&mut self) -> &mut Member {
        &mut self.member
    }

    /// The relay client.
    pub fn relay(&self) -> &RelayClient {
        &self.relay
    }

    /// The joined relay group id.
    pub fn group_id(&self) -> Result<&str, ClientError> {
        self.group_id.as_deref().ok_or(ClientError::NotInGroup)
    }

    /// Generate and publish one single-use KeyPackage for `suite`; returns its `kp_id`.
    pub fn publish_key_package(&self, suite: Suite) -> Result<String, ClientError> {
        let key_package = self.member.key_package(suite)?;
        let digest = Sha256::digest(&key_package);
        let suffix: String = digest[..12]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let kp_id = format!("kp-{suffix}");
        self.relay
            .publish_key_package(&kp_id, self.member.principal(), suite, &key_package)?;
        Ok(kp_id)
    }

    /// Register `group_id` on the relay and create the local group using `suite` at epoch 0.
    pub fn create_group(&mut self, group_id: &str, suite: Suite) -> Result<(), ClientError> {
        self.relay.create_group(group_id, suite)?;
        self.member.create_group(group_id, suite)?;
        self.group_id = Some(group_id.to_owned());
        Ok(())
    }

    /// Submit a staged Commit. On relay acceptance it is merged; on rejection it is discarded.
    pub fn submit(&mut self, pending: PendingCommit) -> Result<CommitReceipt, ClientError> {
        let group_id = self.group_id()?.to_owned();
        let welcome = pending
            .welcome
            .as_ref()
            .map(|(recipient, bytes)| (recipient.as_str(), bytes.as_slice()));
        match self
            .relay
            .submit_commit(&group_id, pending.from_epoch, &pending.commit, welcome)
        {
            Ok(receipt) => {
                let local = self.member.confirm_commit()?;
                if receipt.new_epoch != local {
                    return Err(ClientError::EpochMismatch {
                        local,
                        relay: receipt.new_epoch,
                    });
                }
                self.own_seqs.insert(receipt.commit_seq);
                Ok(receipt)
            }
            Err(error) => {
                self.member.discard_commit()?;
                Err(error)
            }
        }
    }

    /// Claim `principal`'s KeyPackage from the relay and commit an add with its Welcome.
    pub fn add(&mut self, principal: &str) -> Result<CommitReceipt, ClientError> {
        let key_package = self
            .relay
            .consume_key_package(principal, self.member.suite()?)?;
        let pending = self.member.add_member(principal, &key_package)?;
        self.submit(pending)
    }

    /// Commit the removal of `principal`.
    pub fn remove(&mut self, principal: &str) -> Result<CommitReceipt, ClientError> {
        let pending = self.member.remove_member(principal)?;
        self.submit(pending)
    }

    /// Commit a path update that rotates this member's keys.
    pub fn update(&mut self) -> Result<CommitReceipt, ClientError> {
        let pending = self.member.self_update()?;
        self.submit(pending)
    }

    /// Encrypt and post an application message; returns its relay sequence number.
    pub fn send(&mut self, plaintext: &[u8]) -> Result<u64, ClientError> {
        let group_id = self.group_id()?.to_owned();
        let epoch = self.member.epoch()?;
        let message = self.member.encrypt(plaintext)?;
        let envelope = self.relay.submit_message(&group_id, epoch, &message)?;
        self.own_seqs.insert(envelope.seq);
        Ok(envelope.seq)
    }

    /// Look for a Welcome addressed to this principal and join its group.
    pub fn join(&mut self) -> Result<u64, ClientError> {
        let welcomes = self
            .relay
            .welcomes(self.member.principal(), self.welcome_cursor)?;
        let mut last_error = ClientError::Relay {
            status: None,
            code: "no_welcome".to_owned(),
        };
        for envelope in welcomes {
            self.welcome_cursor = envelope.seq;
            let result = envelope.blob().and_then(|bytes| self.member.join(&bytes));
            match result {
                Ok(epoch) => {
                    self.group_id = Some(envelope.group_id.clone());
                    self.cursor = envelope.seq;
                    return Ok(epoch);
                }
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }

    /// Read every envelope after the cursor in relay order and apply it.
    ///
    /// Own Commits and messages are skipped. Welcomes are not group traffic. A rejected envelope
    /// is reported and the read continues, so one forged blob cannot stall the reader.
    pub fn sync(&mut self) -> Result<Vec<Received>, ClientError> {
        let group_id = self.group_id()?.to_owned();
        let mut received = Vec::new();
        loop {
            let page = self.relay.envelopes(&group_id, self.cursor, PAGE_LIMIT)?;
            if page.is_empty() {
                return Ok(received);
            }
            for envelope in page {
                if envelope.seq <= self.cursor {
                    return Err(ClientError::Relay {
                        status: None,
                        code: "non_monotonic_sequence".to_owned(),
                    });
                }
                self.cursor = envelope.seq;
                if envelope.kind == "welcome" || self.own_seqs.contains(&envelope.seq) {
                    continue;
                }
                let outcome = envelope
                    .blob()
                    .and_then(|bytes| self.member.process(&bytes));
                received.push(Received {
                    seq: envelope.seq,
                    kind: envelope.kind,
                    outcome,
                });
            }
        }
    }
}
