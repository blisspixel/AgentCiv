"""Scripted, offline receipt replay. See analysis.md for the frozen design."""

import argparse
import json
from collections import Counter
from itertools import product
from pathlib import Path
from typing import Any, Iterable

Row = dict[str, Any]
ARMS = ("single", "best", "pool", "coordinator", "combined", "staged")
FAULTS = ("clean", "stale", "duplicate", "forged", "delayed", "uneven", "silent")
LIMITS = dict(lookups=6, sends=32, reads=64, actions=128, context=65536)


def encode(data: object) -> str:
    return json.dumps(data, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def size(data: object) -> int:
    return len(encode(data).encode())


def derive(task: str, receipts: Iterable[Row]) -> Row:
    distinct = {r["card"]["root"]: r["card"] for r in receipts}
    cards = sorted(distinct.values(), key=lambda c: c["step"])
    trace: list[int] = []
    answer: int | None = None
    if task == "ordered":
        for step, card in enumerate(cards):
            if card["step"] != step:
                break
            value = card["value"]
            if card["op"] == "set":
                answer = value
            elif answer is not None:
                answer = answer + value if card["op"] == "add" else answer * value
            assert answer is not None
            trace.append(answer)
    elif cards:
        values = [c["value"] for c in cards]
        answer = max(values) if task == "exploration" else sum(values)
    return dict(answer=answer, roots=sorted(distinct), trace=trace)


def replay(case: Row, arm: str, fault: str, reverse: bool) -> Row:
    task, opening = case["task"], case["opening"]
    cards = {c["id"]: c for c in case["cards"]}
    board = arm in ("combined", "staged")
    staged = arm == "staged"
    workers = ["w0"] if arm == "single" else ["w0", "w1", "w2"]
    target = "desk" if arm == "coordinator" else "review"
    actors = workers + ["review"] + (["desk"] if target == "desk" else [])
    cost = Counter(
        bytes=0,
        evidence_bytes=0,
        envelope_bytes=0,
        verdict_bytes=0,
        sends=0,
        reads=0,
        read_bytes=0,
        lookups=0,
        context=len(actors) * size([case["prompt"], opening]),
    )
    log: list[Row] = []
    pending: list[Row] = []
    ledger: dict[str, Row] = {}
    inbox: dict[str, dict[str, Row]] = {a: {} for a in actors}
    seen: dict[str, list[str]] = {a: [] for a in actors}
    votes: dict[str, dict[str, int]] = {a: {} for a in workers}
    responded: set[str] = set()
    stopped: set[str] = set()
    decisions: list[Row] = []
    deadlines: Row = {}
    injected = False

    def event(kind: str, actor: str, **fields: Any) -> None:
        log.append(dict(tick=tick, kind=kind, actor=actor, **fields))
        cost["actions"] += 1

    def send(
        actor: str,
        evidence: list[Row],
        audience: list[str],
        verdict: int | None,
        delay: int = 0,
        epoch: int = 1,
        snapshot: Row | None = None,
    ) -> None:
        cost["sends"] += 1
        packet = dict(
            id=str(cost["sends"]),
            author=actor,
            epoch=epoch,
            evidence=evidence,
            verdict=verdict,
            observed=seen[actor].copy() if snapshot is None else snapshot["observed"],
            derivation=(
                snapshot["derivation"]
                if snapshot is not None
                else derive(task, inbox[actor].values())
            )
            if verdict is not None
            else None,
        )
        # Partition each packet without counting commas or brackets twice.
        empty = dict(packet, evidence=[])
        payload_size = size(packet) - size(empty)
        answer_size = (
            size(verdict) + size(packet["derivation"]) if verdict is not None else 0
        )
        cost["evidence_bytes"] += payload_size
        cost["verdict_bytes"] += answer_size
        cost["envelope_bytes"] += size(empty) - answer_size
        cost["bytes"] += size(packet)
        event("send", actor, packet=packet, audience=audience, arrival=tick + delay)
        pending.append(log[-1])

    delivered: dict[str, set[str]] = {a: set() for a in actors}

    def deliver() -> None:
        for sent in pending:
            if sent["arrival"] != tick:
                continue
            msg = sent["packet"]
            author, evidence = msg["author"], msg["evidence"]
            for actor in sent["audience"]:
                # A peer reads the header, opening only previously unseen roots.
                old = {r["card"]["root"] for r in inbox[actor].values()}
                opened = [
                    r
                    for r in evidence
                    if actor not in workers or r["card"]["root"] not in old
                ]
                n = size(dict(msg, evidence=opened))
                cost.update(reads=1, read_bytes=n, context=n)
                reason = "ok"
                if msg["epoch"] != 1:
                    reason = "stale"
                elif any(
                    ledger.get(r["id"]) != r
                    or (author != "desk" and r["worker"] != author)
                    for r in evidence
                ):
                    reason = "forged"
                elif evidence and all(r["id"] in delivered[actor] for r in evidence):
                    reason = "duplicate"
                event(
                    "receive",
                    actor,
                    message=msg["id"],
                    status=reason,
                    opened=[r["id"] for r in opened],
                )
                if reason != "ok":
                    cost[reason] += 1
                    continue
                delivered[actor].update(r["id"] for r in evidence)
                seen[actor].append(msg["id"])
                inbox[actor].update({r["id"]: r for r in opened})
                if actor in workers and msg["verdict"] is not None:
                    votes[actor][author] = msg["verdict"]
                if actor == target and evidence:
                    responded.add(author)

    def review() -> Row:
        # Rebuild only from delivered envelopes and the original lookup history.
        history = {
            e["receipt"]["id"]: e["receipt"] for e in log if e["kind"] == "observe"
        }
        sent = {e["packet"]["id"]: e["packet"] for e in log if e["kind"] == "send"}
        retained: dict[str, Row] = {}
        for e in log:
            if (
                e["actor"] == "review"
                and e["kind"] == "receive"
                and e["status"] == "ok"
            ):
                for receipt in sent[e["message"]]["evidence"]:
                    if receipt != history.get(receipt["id"]):
                        raise ValueError("invalid retained receipt")
                    retained[receipt["id"]] = receipt
        available = list(retained.values())
        if arm == "best":
            groups = [[r for r in available if r["worker"] == w] for w in workers]

            def rank(group: list[Row]) -> int:
                if task == "exploration":
                    return max(int(r["card"]["value"]) for r in group)
                return len(derive(task, group)["roots"])

            available = max(filter(bool, groups), key=rank, default=[])
        result = derive(task, available)
        result.update(
            receipts=[r["id"] for r in available],
            tick=tick,
            prior=10 if decisions else None,
            missing=sorted(set(workers) - responded),
        )
        event("review", "review", result=result)
        return result

    schedule: dict[int, list[tuple[str, str]]] = {}
    for i, pair in enumerate(("ad", "be", "cf")):
        worker = workers[i % len(workers)]
        if fault == "silent" and worker == workers[-1]:
            continue
        for j, key in enumerate(pair[::-1] if reverse else pair):
            when = (
                1 + 2 * i + j
                if arm == "single"
                else (1 if not j else 3 + i + int(staged))
            )
            if fault == "uneven" and i == 2 and j:
                when += 4
            schedule.setdefault(when, []).append((worker, key))

    reveals: list[tuple[int, str, list[str], int, Row]] = []
    desk_count = 0
    for tick in range(1, 17):
        for worker, key in schedule.get(tick, []):
            if worker in stopped:
                continue
            receipt = dict(id=key, worker=worker, tick=tick, card=cards[key])
            ledger[key] = inbox[worker][key] = receipt
            cost.update(lookups=1, context=size(receipt))
            event("observe", worker, receipt=receipt, observed=seen[worker].copy())
        for due, actor, peers, opinion, snapshot in reveals:
            if due == tick:
                send(actor, [], peers, opinion, snapshot=snapshot)
        for w in workers:
            own = [r for r in ledger.values() if r["worker"] == w]
            fresh = [r for r in own if r["tick"] == tick - 1]
            if not board and (
                len(own) != (6 if arm == "single" else 2) or own[-1]["tick"] != tick - 1
            ):
                continue
            if not fresh:
                continue
            audience = [target] + (
                [p for p in workers if p != w and not (fault == "silent" and p == "w2")]
                if board
                else []
            )
            calc = derive(task, inbox[w].values())["answer"]
            vote = opening if calc is None else calc
            payload = fresh if board else own
            delay = 0
            if fault == "delayed" and any(r["id"] == "f" for r in payload):
                delay = 11 - tick
            if not injected and fault in ("forged", "stale", "duplicate"):
                injected = True
                if fault != "duplicate":
                    fake = payload[0]
                    if fault == "forged":
                        fake = dict(fake, card=dict(fake["card"], value=999))
                    send(w, [fake], audience, opening, epoch=int(fault != "stale"))
            send(w, payload, audience, None if staged else vote, delay)
            if fault == "duplicate" and cost["sends"] == 1:
                send(w, payload, audience, None if staged else vote, delay)
            if staged:
                snapshot = dict(
                    observed=seen[w].copy(), derivation=derive(task, inbox[w].values())
                )
                reveals.append((tick + 1 + delay, w, audience, vote, snapshot))
        deliver()
        if board and tick == 2:
            for w in workers:
                if list(votes[w].values()).count(opening) >= 2:
                    stopped.add(w)
                    event("stop", w, observed=seen[w].copy())
        if target == "desk" and tick >= 9 and len(inbox["desk"]) > desk_count:
            desk_count = len(inbox["desk"])
            event("merge", "desk", observed=seen["desk"].copy())
            send(
                "desk",
                list(inbox["desk"].values()),
                ["review"],
                derive(task, inbox["desk"].values())["answer"],
                1,
            )
        if tick in (10, 16):
            decisions.append(review())
            if tick == 10:
                deadlines = dict(cost)
    return dict(
        case=case["id"],
        task=task,
        arm=arm,
        fault=fault,
        reverse=reverse,
        events=log,
        decisions=decisions,
        deadline_cost=deadlines,
        cost=dict(cost),
        stopped=sorted(stopped),
        failed=[k for k, v in LIMITS.items() if cost[k] > v],
    )


def score(run: Row, gold: Row) -> Row:
    observed = [e["receipt"] for e in run["events"] if e["kind"] == "observe"]
    roots = gold["roots"]
    for r in observed:
        if roots[r["id"]] != r["card"]["root"]:
            raise ValueError("independent root mismatch")
    deadline, later = run["decisions"]
    required = set(gold["required"])

    def success(d: Row) -> bool:
        return bool(
            d["answer"] == gold["answer"]
            and required <= set(d["roots"])
            and d["trace"] == gold["trace"]
        )

    answer = deadline["answer"]
    cost = run["cost"]
    return dict(
        success=success(deadline),
        error=answer is not None and answer != gold["answer"],
        corrected=answer == gold["answer"],
        abstention=answer is None,
        preserved=gold["objection"] in deadline["receipts"],
        missing=len(deadline["missing"]),
        missed=len(required - set(deadline["roots"])),
        redundant=len(observed) - len({roots[r["id"]] for r in observed}),
        false_accepted=sum(
            1
            for e in run["events"]
            if e["kind"] == "receive"
            and e["status"] == "ok"
            and e["actor"] == "review"
            and e["message"] == "1"
            and run["fault"] in ("stale", "forged")
        ),
        rejected=sum(cost.get(k, 0) for k in ("stale", "forged", "duplicate")),
        returned=success(later),
        recovered=success(later) and not success(deadline),
        elapsed=max(
            (
                e["tick"]
                for e in run["events"]
                if e["kind"] == "receive" and e["actor"] == "review"
            ),
            default=0,
        ),
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--events", action="store_true")
    args = parser.parse_args()
    folder = Path(__file__).parent
    cases = json.loads((folder / "inputs.json").read_text())
    gold = {g["id"]: g for g in json.loads((folder / "gold.json").read_text())}
    if len(cases) != 8 or len(gold) != 8 or {c["id"] for c in cases} != set(gold):
        raise ValueError("case inventory mismatch")
    rows: list[Row] = []
    contrasts: list[Row] = []
    for case, fault, reverse in product(cases, FAULTS, (False, True)):
        arms: dict[str, Row] = {}
        for arm in reversed(ARMS) if reverse else ARMS:
            run = replay(case, arm, fault, reverse)
            run["score"] = score(run, gold[case["id"]])
            if args.events:
                print(encode(run))
            del run["events"]
            rows.append(run)
            arms[arm] = run
        for a, b in (("combined", "pool"), ("staged", "pool"), ("staged", "combined")):
            x, y = arms[a], arms[b]
            comparable = all(
                x["cost"][k] <= y["cost"][k] for k in ("actions", "bytes", "context")
            )
            contrasts.append(
                dict(
                    case=case["id"],
                    fault=fault,
                    reverse=reverse,
                    arm=a,
                    baseline=b,
                    comparable=comparable
                    and x["score"]["elapsed"] <= y["score"]["elapsed"],
                    **{
                        k: x["score"][k] - y["score"][k]
                        for k in ("success", "error", "preserved")
                    },
                )
            )
    failures = sum(bool(r["failed"]) for r in rows)
    if not args.events:
        print(
            encode(
                dict(limits=LIMITS, failures=failures, runs=rows, contrasts=contrasts)
            )
        )
    if failures:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
