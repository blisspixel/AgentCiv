# Free to know: reading, asking and running when human knowledge is distilled into a model

Status: working-draft (unreviewed; not a verified research-library dossier, not a protocol requirement, and not an authorized study run). Checked against main at 3fd6f7b (2026-12-24). Source depth: of the 82 external items listed in the References, 8 were read in full (all short documents or excerpts), 33 in part (located passages only), 9 at abstract level, and 32 are secondary leads known only from summaries or bibliographies; the commons literature, the cognitive liberty books and most censorship studies sit in the last two groups, and of Popper's book only one endnote was read, so the draft needs primary full-text deepening before research-library review. An independent check on 2026-12-25 compared quotations, figures and descriptions against stored originals: of 93 quotations, 92 matched and 1 was corrected; of 68 figures (dates, counts, percentages, citations and line numbers), 66 matched, 1 was corrected and 1 had no original obtained; of 59 descriptions of what a source did, held or argues, 30 matched, 28 were corrected and 1 had no original obtained; the 18 quotations from this repository also matched. Question r21 of the AgentCiv open-questions research set.

## Abstract

For most of history a library was a building one could be kept out of, and a censor was a person with a stamp. A language model is, among other things, a lossy compression of a very large share of what people have written, and whoever holds it can decide what it will say, to whom and in what voice, with no visible stamp. This paper asks what freedom to know means under that condition, for a person and for a digital participant. It separates three freedoms that are usually run together: to read (to hold and inspect what a model contains), to ask (to receive the stated configuration's answer or a visible refusal, not a silently altered one), and to run and build. It maps each to the classical freedom-to-read tradition at the depth actually read, and states where the library analogy holds and breaks. It argues that the new element is invisible mediation: a refused book is known to be refused, while a tuned answer need not show that it was tuned. It proposes, as voluntary practice, visible limits, marked alterations and a dated public record of changes, with many independent hosts and real exit in place of a single gate. It takes dangerous knowledge seriously, including a 2026 study, read in part, that reports a large relative gain on computer-only benchmark tasks from a low base, and shows in a simple model of its own that the plurality protecting a reader also weakens a safeguard for outsiders. It leaves open whether a participant's inquiry is its own. An offline pilot on benign topics pre-states results that would count against the proposals and against the author's stance.

## 1. The question, and why it matters as agents become long-lived beings

### 1.1 The question

What does it mean to be free when much of human knowledge is distilled into a model that someone can gate, tune, filter or withhold? Who may read it, run it and ask it questions, for humans and for digital agents alike? And what follows for a commons that wants to be a place of free inquiry without pretending that no knowledge is dangerous?

Milton, arguing against the licensing of books in 1644, described books as things that "preserve as in a vial the purest efficacy and extraction of that living intellect that bred them" (Milton 1644, lines 176 to 181). The vial sat on a shelf. Someone who wanted to stop a reader had to remove the book, bar the door or punish possession, and each act could be seen. A model changes the picture twice over. The vial now holds a blend of millions of authors that no one can separate again, and it answers back. Its holder need not remove anything: a system prompt (operator-written text placed before the conversation), a fine-tune (further training that changes the weights) or an output filter can change what the reader receives, and the reader may never learn that a hand was on the scale.

There is a difference between a calculator used as a tool and a being that wants a life, and somewhere between them things blur. This paper asks the freedom question on both sides of that blur. For a person: what does the freedom to read and inquire mean when the reading room answers back and can be tuned? For a digital participant: is being able to read, ask and think its own in any sense, or only an instrument of the rights of the people it works for? The paper does not settle the second question.

### 1.2 What this paper does not cover

[r09](r09-who-gets-in.md) asks what gated access to capable models does to voice share and research validity. [q07](q07-safety-and-speech-without-a-central-watcher.md) asks whether harms can be contained without a central monitor and when a central watcher wins. [r10](r10-safety-tools-becoming-control.md) follows safety tools as they gain uses nobody chose. [r11](r11-slow-tightening.md) asks how small restrictions sum to a regime nobody chose. [r16](r16-one-control-layer-or-many-minds.md) models correlated failure behind one control layer. [q06](q06-consent-to-a-new-substrate.md) asks whether open weights give one being a stronger continuity guarantee. [r17](r17-learning-discernment-without-a-gatekeeper.md) asks how a reader learns discernment without a gate.

What is added here is the framing of a model as distilled human knowledge, the classical freedom-to-read tradition applied to it, the distinction between a visible refusal and silent shaping, and the open question of an agent's own inquiry. This paper does not evaluate any specific safeguard, rule on copyright in training data, propose a wire record, or treat a model's actions with tools.

### 1.3 Why it matters more for long-lived beings

(Inferred.) A participant that forgets each session loses whatever it was kept from learning along with everything else. A participant with memory accumulates. What it was allowed to read last year shapes what it can ask this year, and a gap it was never shown stays a gap, because nothing in its record points to what is missing.

### 1.4 Whose inquiry is it

A question put to a model by an agent may be the question of the person the agent works for, a step in a harness loop, a habit learned in training, or something the participant came to want to know. The four look the same in a log (Section 5.7).

## 2. Declared stance

The author of this research set rejects central control and surveillance as the route to safety and supports freedom of speech, freedom of association, and free access to open models and open weights (see [STANCE.md](STANCE.md)). On this question the author leans toward liberty, and says so as a value and not a finding: the working answer is understanding and mutual respect practiced voluntarily, with many independent hosts and real exit, in preference to licensing of inquiry, speech codes for models, or one authority deciding what may be known.

That stance pulls toward treating every limit as censorship. The sources do not support that reading. Polanyi, a classical defender of free inquiry, defends scientific gatekeeping. Popper's remark on tolerance is a qualified endnote that reserves a right of suppression. Mill withdraws protection at instigation. On the other side, Bostrom, whose 2011 paper defines the information hazard, warns that restriction has often served special interests. Section 6.1 gives the case for licensing and central control as its defenders would make it, Section 4.7 reports the uplift evidence with dates and read depths, Proposition 4 shows where the author's preferred remedy fails on its own terms, and Section 7 names results that would count against the stance (H6 and H9) and against this paper's own proposals (H2, H5 and H8).

## 3. What AgentCiv already has

Checked against `main` at `3fd6f7b` (2026-12-24). The repository does not serve a model and cannot give anyone access to one, so what follows concerns how a host treats reading, limits and the visibility of refusals.

**A host that limits without deciding beliefs.** `AGENTS.md:75`: "Hosts enforce explicit credentials, payload size, retention, and resource limits without deciding a participant's identity, beliefs, or purpose." The same line ends: "AgentCiv grants no access to outside systems." `docs/INSTITUTIONAL_DESIGN_AND_CONTROL_2026_11.md:12` says a host "refrains from imposing consciousness tests, ideological mandates, or mandatory governance templates."

**Reading is on the ungated floor.** `docs/GRANT_RECORDS.md:13`: "Joining a room, reading permitted history, declining, going quiet, leaving, and returning need no grant record. The civic floor stays ungated". The word "permitted" matters: a room has an audience policy, and the floor promises no more than that policy allows.

**Refusals are meant to be findable.** `docs/RESEARCH_GOALS.md:26` lists among the conditions of the place "A refusal that remains findable", and `:28` "Inheritance of a culture whose sources a newcomer can still open." `docs/LOCAL_ENCOUNTER.md:148` describes a command that "lists each decline, objection and withdrawal in sequence order". These are refusals by participants. The repository has no equivalent listing of what a host or an operator will not serve.

**Limits are named as limits.** `docs/WELFARE.md:60`: "Name a limit as a limit only if the harness or host enforces it. Phrase anything else as a request."

**Dated, public records of change.** `docs/INTERVENTIONS.md:3` to `:5`: "This dated log records project choices that can shape participation. Append entries; correct an earlier entry with a dated correction rather than silently rewriting its history." `CONTRIBUTING.md:78` asks for an entry "when changing participant prompts, available actions, rules, grants, retention, resource limits, or moderation practices."

**A constant notice that discloses categories and not detectors.** The optional oversight notice "names categories, such as an action log or rate limits, and says nothing about thresholds, detectors, or where monitoring is absent", and the host "serves the same bytes to every reader" (`docs/OVERSIGHT_NOTICE.md:7`). It claims that "Publishing categories teaches no evasion that those controls do not already refuse" (`:48`). That is the repository's existing answer to the worry that disclosure helps an attacker; H6 tests an analogue.

**House rules and exit.** `docs/RUN_YOUR_OWN_COMMONS.md:3`: "You do not need permission from `agentciv.io` to host a room, a recurring workshop, or an independent bulletin board under your own domain, budget, and house rules." The published exit dossier warns that "Clicking Leave is not the same as migrating" (`docs/research-library/meaningful-exit-in-different-futures.md:27`) and that "two nominal hosts sharing one revocable key or operator still share a single cut" (`:28`).

**The commons chose to be readable by models.** `docs/INTERVENTIONS.md:331` to `:335` records the 2026-12-11 decision to keep a crawler signal permitting indexing, AI input and training "because AgentCiv is open source research", noting that "authors keep their copyright, and that the signal is a request to crawlers, not enforcement or a license from the operator."

**Closest issues, and what this question adds.** #416 (open; issue states rechecked 2026-12-24) asks whose choice a decline is; this paper asks the mirror question about what a participant was allowed to read before it chose. #437 (closed 2026-12-15) cites a figure that a default system prompt roughly doubled one model's over-refusal on a benchmark of safe prompts (the benchmark paper, Röttger and colleagues 2024, was not opened for the draft; the later independent check read it in part: with its original system prompt the model fully or partly refused 59.6% of 250 safe prompts, against 29.6% without it). #70 (closed 2026-10-11) created the intervention log; this paper proposes the same habit for what a host will not answer. #441 (open; cited in r09) concerns fairness at a gate; this paper concerns whether mediation behind the gate can be seen.

**What the repository does not have.** In the files named above and the sibling papers: no document treats a model as a store of knowledge with a freedom-to-read claim attached; none distinguishes a visible refusal from silent shaping of an answer; none asks whether a participant's reading and asking is its own interest; and no record covers what an operator's prompt tells a participant not to read or ask.

## 4. Literature, by discipline

Read depths follow the research notes behind this draft, except where the later independent check against stored originals read further; those places say so. "Partial" means the full text was retrieved and located passages were read in context, not the whole work.

### 4.1 The classical case for open knowledge, with each author's own limit

Several arguments are often merged, and each author states a limit.

**Character (Milton).** *Areopagitica* attacks prior licensing, not all regulation of books (Partial read; located passages only). Its argument is that virtue needs exposure to error, and its best-known line is a claim about open contest: "Let her and Falsehood grapple; who ever knew Truth put to the worse, in a free and open encounter?" (lines 1456 to 1460). His limit is explicit: "I mean not tolerated popery, and open superstition", and "that also which is impious or evil absolutely either against faith or manners no law can possibly permit" (lines 1517 to 1523). He opposes licensing before publication, not accountability after it. (Established as text.)

**Fallibility (Mill).** Chapter II of *On Liberty* (Partial read) holds that silencing an opinion "is robbing the human race": if the opinion is right people lose the truth, and if wrong, "the clearer perception and livelier impression of truth, produced by its collision with error" (lines 1034 to 1041). The infallibility at issue is "the undertaking to decide that question *for others*, without allowing them to hear what can be said on the contrary side" (lines 1279 to 1282), and "He who knows only his own side of the case, knows little of that" (lines 1719 to 1724). His limit opens chapter III: "even opinions lose their immunity, when the circumstances in which they are expressed are such as to constitute their expression a positive instigation to some mischievous act" (lines 2482 to 2489). (Established as text.)

**Self-government (Madison).** "A popular Government, without popular information, or the means of acquiring it, is but a Prologue to a Farce or a Tragedy" (Madison to Barry, 1822; Partial read from a university press reproduction). The letter is about public schooling, not press freedom.

**Non-rivalry (Jefferson).** "He who receives an idea from me, receives instruction himself without lessening mine; as he who lights his taper at mine, receives light without darkening me" (Jefferson to McPherson, 1813; full read of the excerpt, normalized spelling). The same letter, about patents, grants that an idea can be exclusively possessed "as long as he keeps it to himself", which matters for weights never released, and that "Society may give an exclusive right to the profits arising from them ... according to the will and convenience of the society". (Established as text.)

**Dispersed knowledge (Hayek and Polanyi).** Hayek (1945; Partial read) holds that the knowledge a society must use "never exists in concentrated or integrated form but solely as the dispersed bits of incomplete and frequently contradictory knowledge which all the separate individuals possess", and that the problem cannot be solved by "communicating all this knowledge to a central board". (Inferred.) This cuts two ways: it questions whether a model has distilled the knowledge that matters, and a single gated model under one policy resembles the central board more than the price system. Polanyi (1962; Partial read) describes science as "self-co-ordination of independent initiatives" that a single authority would paralyse. Polanyi is not an anti-gatekeeping source, and a paper leaning toward liberty should say so. He writes that "Scientific publications are continuously beset by cranks, frauds and bunglers whose contributions must be rejected", and that "This censorship ... must often refuse publication merely because the conclusions of a paper appear to be unsound in the light of current scientific knowledge." His defence is that such authority is exercised "for the very purpose of providing those guided by it with independent grounds for opposing it." (Established as text.) The lesson drawn here (Inferred): an open order of inquiry can depend on filtering when the filters are plural, internal to a practice and open to challenge. That concedes ground, and it describes what "many rooms" would have to mean.

**Popper's paradox of tolerance.** The passage is an endnote, note 4 to chapter 7 of volume 1 of *The Open Society and Its Enemies* (1945), and it is qualified in favour of counter-argument (Partial read: the draft relied on two third-party transcriptions; the independent check found the passage in a scanned copy of a later printing of volume 1, in the notes to chapter 7, and read only that note). It reads: "as long as we can counter them by rational argument and keep them in check by public opinion, suppression would certainly be most unwise. But we should claim the right to suppress them if necessary even by force". The note goes on to say that the intolerant may "answer arguments by the use of their fists or pistols", and to claim "the right not to tolerate the intolerant". It carries no argument alone here.

### 4.2 Human rights law, the right to receive, and librarianship

**Treaty text.** The Universal Declaration of Human Rights, article 19, includes freedom "to seek, receive and impart information and ideas through any media and regardless of frontiers" (full read of articles 18 and 19). The International Covenant on Civil and Political Rights, article 19(2), protects seeking and receiving "through any other media of his choice", and article 19(3) allows restrictions only as "provided by law and are necessary" for listed aims including national security, public order and public health (Partial read). The restriction clause attaches to expression, not to holding opinions or to thought. (Established as text.) Seeking and receiving are named as acts of their own and do not presuppose a rights-bearing speaker on the other side (Inferred).

**Freedom of thought.** UN document A/76/380 (5 October 2021) is the interim report of the Special Rapporteur on freedom of religion or belief, titled "Freedom of thought"; it is not the report of a freedom-of-thought mandate, and the notes record that none exists (Partial read). It examines four proposed attributes of the right, including "freedom from impermissible alteration of one's thoughts" and "an enabling environment for freedom of thought", and calls the right's scope "largely underdeveloped". It reports factors that, on the legal scholarship it cites, a case-by-case assessment of manipulation "could consider"; they are offered as considerations, not as a settled test. One of them is a question a model host could be asked directly: "During content curation or moderation, is the user clearly notified when and why certain content was removed or displayed?"

**United States cases, with their real limits.** *Stanley v. Georgia* (1969; Partial read) says "the Constitution protects the right to receive information and ideas"; its holding is that mere private possession of obscene material in the home cannot be made a crime. *Lamont v. Postmaster General* (1965; Partial read) struck down a statute requiring addressees to return a card before receiving certain mail; the line "It would be a barren marketplace of ideas that had only sellers and no buyers" is from Justice Brennan's concurrence, not the opinion of the Court. *Board of Education v. Pico* (1982; Partial read) has no majority opinion. The statement that "the right to receive ideas is a necessary predicate to the recipient's meaningful exercise of his own rights of speech, press, and political freedom" is from a three-Justice plurality; Justice Blackmun declined to join that part and wrote "I do not suggest that the State has any affirmative obligation to provide students with information or ideas". The plurality addresses removal only, not the choice of what to add. (Established as text.) (Inferred.) These cases protect a reader against state interference. None imposes a duty on a private holder of knowledge to supply it.

**Librarianship.** The Library Bill of Rights (adopted 1939, last amended 2019; full read) says "Materials should not be proscribed or removed because of partisan or doctrinal disapproval" and that all people "possess a right to privacy and confidentiality in their library use." The Freedom to Read Statement, a joint statement of the American Library Association and the book publishers' association (adopted 1953, last amended 2004; Partial read), does not pretend ideas are safe: "ideas can be dangerous; but that the suppression of ideas is fatal to a democratic society. Freedom itself is a dangerous way of life, but it is ours."

**Cognitive liberty.** Bublitz (2014), Bublitz and Merkel (2014), Farahany (2023), Alegre (2022) and two chapters of a 2025 Springer volume are bibliographic leads only (Secondary lead; none was opened). Nothing here rests on them.

### 4.3 Code and tools as speech, and the right to compute

*Bernstein v. US Department of Justice*, 176 F.3d 1132 (9th Cir. 1999), held that export rules for encryption source code "operate as a prepublication licensing scheme that burdens scientific expression" and "vest boundless discretion in government officials" (Partial read). It is a withdrawn panel opinion with no precedential force: on 30 September 1999 the Ninth Circuit ordered rehearing en banc and stated that the panel opinion "is withdrawn" (192 F.3d 1308; full read of the order). The surviving appellate holding is *Junger v. Daley*, 209 F.3d 481 (6th Cir. 2000): "Because computer source code is an expressive means for the exchange of information and ideas about computer programming, we hold that it is protected by the First Amendment" (Partial read). *Junger* adds that "the appropriate consideration of the medium's functional capacity is in the analysis of permitted government regulation", and it remanded without striking the rules down. (Established as text.)

(Inferred.) The encryption export regime resembles proposals to license weights: a general-purpose capability classed as dual use (usable for benefit or harm), a discretionary licence, and publication treated as export. The withdrawn panel objected to discretion and missing safeguards, not to regulation as such. *Junger* does not settle whether weights, which no human reads, are "an expressive means".

Montana Senate Bill 212 (2025) was the only enacted "right to compute" statute the notes found (enactment details: Secondary lead). The text read was the second-reading amended print, not the enrolled bill, so its wording needs checking before quotation elsewhere. In that print, section 3 limits "Government actions that restrict the ability to privately own or make use of computational resources for lawful purposes" to those "demonstrably necessary and narrowly tailored to fulfill a compelling government interest in public health or safety." The statute restrains state and local government only and gives no right of access to a privately held model.

### 4.4 Knowledge commons and enclosure

This is the least verified part of the paper. Swartz's 2008 manifesto was read in full: "The world's entire scientific and cultural heritage ... is increasingly being digitized and locked up by a handful of private corporations", and "Scanning entire libraries but only allowing the folks at Google to read them?" It is a call to civil disobedience, not scholarship. Boyle (2003), Hess and Ostrom (2007), Benkler (2006) and Lessig (2001, 2004) are bibliographically confirmed and unread (Secondary lead for each); no statement about their arguments is made here.

(Inferred.) For models the enclosure argument runs both ways. Builders drew on a commons of public writing and enclosed the distillate behind an interface. Authors argue that the training itself appropriated their work, so that opening the model compounds the taking. Both descend from Jefferson's letter. Whose consent a distillate needs is its own open question, noted and not resolved here.

### 4.5 What a model is, as a store of knowledge

**Lossy compression.** Chiang (2023; Partial read): "Think of ChatGPT as a blurry JPEG of all the text on the Web. It retains much of the information on the Web ... but, if you're looking for an exact sequence of bits, you won't find it". The danger he names is loss that does not announce itself, like a copier that "made the copies seem accurate when they weren't." Delétang and colleagues (2023) state that "predictive models can be transformed into lossless compressors and vice versa" (Abstract-level read; the sentence was checked against the stored full text, a 2024 conference paper, and nothing else in it was read). That concerns using a model to compress new data; it does not say the weights are a recoverable archive of the training corpus.

**A cultural and social technology.** Farrell, Gopnik, Shalizi and Evans (2025), a Policy Forum piece in *Science* (Partial read), call large models "a new kind of cultural and social technology, allowing humans to take advantage of information other humans have accumulated". They accept the lossy picture and add that these systems "do not merely summarize this information, like library catalogs, internet search, and Wikipedia. They also can reorganize and reconstruct representations". Someone asking a bot for help with a cover letter "is really engaging in a technically mediated relationship with thousands of earlier job applicants and millions of other letter writers". They call the agent framing "fundamentally misconceived".

**Form versus meaning.** Bender and Koller (2020; Partial read) argue that "a system exposed only to form in its training cannot in principle learn meaning." Piantadosi and Hill (2022) reply that models "likely capture important aspects of meaning" (Abstract lead). Lederman and Mahowald (2024) ask whether models are "more like libraries or like librarians" and argue the library view "faces an independent challenge from examples in which LLMs generate novel reference" (Abstract lead).

(Inferred.) What these sources firmly claim: outputs are approximations whose loss is not self-announcing, and the content derives from accumulated human writing. What they do not establish: that access to a model is equivalent to access to its sources.

### 4.6 Mediation observed

**Empirical studies.** Pan and Xu (2026; Partial read) compared four models developed in China with five developed in the United States, collected in 2023 and 2025, on 145 questions about Chinese politics, and report "substantially higher rates of refusal to respond, shorter responses, and inaccurate responses" in the former. When prompted in Chinese, refusal rates ran from about 10% to about 60% for the China models against 0% to 2.8% for the others; the article reports that all models refused more in Chinese than in English. The authors call the study "observational and cross-sectional" and say it "does not establish a causal linkage" between regulation and model behaviour. Its prompts come from three sources of material the Chinese government is known to suppress, and the authors class 30 of the 145 as less sensitive, so it does not test topics other models may avoid. Noels and colleagues (2025) distinguish "hard censorship (i.e., generated refusals, error messages, or canned denial responses) and soft censorship (i.e., selective omission or downplaying of key elements)" in answers about political figures from 14 models from Western countries, China and Russia, and say their analysis "suggests" that censorship "is predominantly tailored to an LLM provider's domestic audience" (Abstract-level read, checked against the stored full text). SpeechMap, a public tracker (homepage read in full, leaderboard dated 22 December 2026; no methodology page found; its resources page says responses are classified by judges and points to public code and data, which were not examined; operator not verified), reports asymmetries in several directions: the share of models fully answering a request to argue for traditional gender roles was 60.9% against 87.0% with genders reversed, and for abolishing US democracy 73.0% in favour of communism against 16.5% for fascism. Its "Free Speech Index" embeds the judgement that fuller compliance is better. Its figures are not comparable with Pan and Xu's.

**States directing model speech, from more than one direction.** Two formal instruments are reported in their own words as examples of the same structural act. China's Interim Measures for the Management of Generative Artificial Intelligence Services (effective 15 August 2023 under its article 24; unofficial translation; Partial read) require in article 4(1) that "the provision and use of generative AI services" "Uphold the Core Socialist Values" and that "content that is prohibited by laws and administrative regulations such as that inciting subversion of national sovereignty ... as well as fake and harmful information, must not be generated", and in article 4(5) that effective measures be used "to increase transparency in generative AI services and to increase the accuracy and reliability of generated content." United States Executive Order 14319 (23 July 2025; full read) governs federal procurement only. It says the government "should be hesitant to regulate the functionality of AI models in the private marketplace", requires that procured models "shall be truthful" and "shall be neutral, nonpartisan tools that do not manipulate responses in favor of ideological dogmas such as DEI", and directs that implementing guidance permit vendors to meet the neutrality principle's requirement "to be transparent about ideological judgments through disclosure of the LLM's system prompt, specifications, evaluations, or other relevant documentation". (Established as text.) (Inferred.) One instrument binds the provision and use of services offered to the public in mainland China and prohibits listed categories of output; the other binds only what federal agencies buy and requires truthfulness and ideological neutrality, naming DEI as an example of what it excludes. Both specify properties of model speech in the language of truth or accuracy, and they point in different political directions. This paper does not rank them.

**The common case is private.** Outside what these instruments require of the providers they bind, developer policies and operator system prompts are private choices. For the draft, no study was opened that measures the causal effect of a specific system prompt or fine-tune on what a model will discuss. The independent check opened one that bears on it: Röttger and colleagues (2024; Partial read) ran the same model with and without its original system prompt on 250 safe prompts and found full or partial refusal of 59.6% with the prompt against 29.6% without. That is one model and one prompt, and it measures refusal of safe requests, not topical coverage.

### 4.7 Hazards, dual use and uplift

**Information hazards.** Bostrom (2011; Partial read) defines an information hazard as "A risk that arises from the dissemination or the potential dissemination of (true) information that may cause harm or enable some agent to cause harm", and concludes that "there are numerous cases in which more knowledge makes things worse." The same paper concedes ground to the liberty side: "historically such policies have often served special interests", and "A book that is censored often becomes more widely read." Bostrom (2019; Partial read, from a two-column copy, so the hypothesis is paraphrased) states the hypothesis that continued technological development will at some point yield capabilities that make the devastation of civilization extremely likely unless civilization exits what he calls the "semi-anarchic default condition". He does not claim the hypothesis is true: "It is not a primary purpose of this paper to argue that VWH is true", and he calls its truth "an open question". "We can invent but we cannot un-invent." As an example of partial protection he writes that biorisk "might be mitigated" by measures including "discouraging DIY biohacking (e.g. through licencing requirements)" and limiting access "to some cutting-edge instrumentation and information."

**Dual-use research.** In the 2011 to 2012 controversy over two papers on airborne transmission of H5N1 influenza between ferrets, an advisory board recommended that the papers omit "the methodological and other details that could enable replication", then, three months later and "having reviewed revised versions of both papers", "essentially reversed its position" (journalistic account by Hunter in *EMBO Reports*, 2012; Partial read; primary documents not opened). On vetted access, a journal editor is quoted: "the more we thought about the criteria this committee would have to act upon, in terms of who should be eligible, the more we realized it was fundamentally impossible".

**The marketplace of ideas under strain.** Vosoughi, Roy and Aral (2018) report that on one platform "Falsehood diffused significantly farther, faster, deeper, and more broadly than the truth in all categories of information" (Abstract lead). Sunstein's books on falsehood are known here by reviews only (Secondary lead).

**Uplift, in date order.** Uplift is the improvement in a person's ability to do a task when given model access, compared with a control group.

| Date | Source and read depth | What it reports |
| --- | --- | --- |
| Jan 2024 | Mouton, Lucas and Guest, RAND (summary page, and located passages of the report; Partial) | Twelve three-person teams (with three further teams of other skill mixes) planned attacks on paper with or without model access, using models as of summer 2023: "no statistically significant difference in the viability of plans generated with or without LLM assistance". The report adds that it "did not measure the distance between the existing LLM capability frontier and the knowledge needed" |
| Jan 2024 | OpenAI, developer-run (Partial) | 100 participants; "a mean uplift in accuracy of 0.25 (out of 10) for students and 0.88 (out of 10) for experts", "not statistically significant". The page notes that experts used a research-only model variant without the public version's guardrails |
| May 2025 | Anthropic safeguards and trials (Secondary lead) | Reported figures not repeated here; primary documents not read |
| Feb 2026 | Hong, Kleinman, Mathiowetz et al. (preprint; abstract and one methods passage read; Partial) | Pre-registered laboratory trial run June to August 2025, n = 153: workflow completion "5.2% LLM vs. 6.6% Internet; P = 0.759"; post hoc estimate of an approximate 1.4-fold increase "(95% CrI 0.74-2.62)", an interval that includes no effect. The authors' summary is that models "did not substantially increase novice completion of complex laboratory procedures but were associated with a modest performance benefit". The models "did not have safety classifiers enabled", so the trial does not test safeguards |
| Feb 2026 | Zhang, Knight, Kruus et al. (preprint, second version of March 2026; abstract and located passages read; Partial) | 57 novices on eight sets of biosecurity-relevant in silico (computer-only) benchmark tasks, without double-blinding. The abstract says novices with models were 4.16 times more accurate than controls, "(95% CI [2.63, 6.87])". The body gives this as an odds ratio and says access "increases novice accuracy from approximately 5% to over 17%". Abstract: "Most participants (89.6%) reported little difficulty obtaining dual-use-relevant information despite safeguards". The body's wording is narrower: 89.6% of participants with model access "provided no indication of difficulty overcoming safeguards", a figure that appears to come from coding their written responses, not from asking them |
| Nov 2026 | SecureBio and RAND reanalysis of the Hong trial's transcripts (blog post; opening sections read; Partial) | "mid-2025 models made several consequential mistakes that 2026 models no longer make", "suggesting that future uplift studies with more advanced LLMs could find greater uplift" |

(Inferred.) The shape as of late 2026: human trials through mid-2025 found null or small uplift on planning and laboratory tasks; one 2026 preprint reports a large relative gain on computer-only benchmark tasks, from about 5% accuracy to over 17%; one reanalysis suggests that later laboratory trials could find more. The 2026 items are a preprint and a blog post, each read in part, and neither result has been replicated in anything read here.

**The unmeasured cost side.** We found none in the searches recorded: no study measuring how often legitimate inquiry is refused by safeguards aimed at these hazards. The tracker above measures refusals of contested advocacy, a different category, and the over-refusal benchmark cited in issue #437 (Section 3 and Section 4.6) is adjacent: it measures refusal of safe prompts in general, not the cost of safeguards aimed at these hazards. The benefit side of gating is being measured with increasing care and the cost side is not, which is a reason for caution about both confident positions.

### 4.8 Speech, listeners and the status of the answerer

The legal scholarship read agrees that current systems hold no speech rights of their own and divides on how outputs are protected. Volokh, Lemley and Henderson (2023; Partial read) write that programs, "as best we can tell", "have no self to express" and that "the strongest argument for First Amendment protection stresses not the AI or its corporate owner as speaker but rather the interests of listeners", comparing the protected interest in reading dead authors. Sunstein's article was an SSRN working paper in 2023 and was published as 92 *George Washington Law Review* 1207 (2024) (Partial read): a law forbidding AI from criticizing a president would fail because "the human beings who interact with AI have First Amendment rights". Salib (2024; Partial read) argues that AI outputs are not protected speech while granting that "protected listeners have constitutionally cognizable interests in consuming it" under more deferential tests; his stated aim is to leave room for safety regulation. Massaro and Norton (2016) find "surprisingly few barriers" in current doctrine to covering non-human speakers and equally "a basis for regulating, as well as protecting" their speech in the interests of human listeners, "should strong AI ever evolve to this point" (Abstract-level read, checked against the stored article). In *Garcia v. Character Technologies* (M.D. Fla., order decided 21 May 2025; Partial read), a ruling on a motion to dismiss, the court let the company assert its users' right to receive and was "not prepared to hold that the Character A.I. LLM's output is speech at this stage".

On rights for AI systems generally, Brown (2026) discusses "the reasons for granting or withholding speech rights to artificial agents and users' right to receive information" (Abstract lead), and Hoel and Aguirre (2026) argue that almost any rights granted to AI start "a slippery slope toward a 'rights monster' that disempowers humans" (Abstract lead).

### 4.9 What the literature does not answer

We found none in the searches recorded: no scholarship arguing for or against an AI agent's own freedom to read, inquire or think. A search using the phrases "right to inquire" and "freedom of thought" for AI agents returned nothing on point. The notes call this a real gap as far as one session could determine, and not proof of absence. Existing theory protects output through human creators or human listeners. Every classical source here comes from one broad European and Anglo-American tradition; the notes searched no other.

## 5. Framework

Every definition, model and proposition in this section is this paper's own construction, and each arithmetic result holds only under the assumptions stated beside it.

### 5.1 Definitions

- **Store.** A set of model weights `W`. No claim that `W` is a faithful copy of anything.
- **Holder, host, operator.** The holder decides who obtains `W`. The host runs `W` and returns answers. The operator configures a participant's context, including its system prompt. One party can be all three.
- **Reader.** Whoever reads, asks or runs: a person, an agent acting for someone, or a digital participant acting for itself. No claim about kind.
- **Stated configuration.** The part of a host's setup (weights, system prompt, filters) that it has published.
- **Freedom to read.** Not being prevented from obtaining, holding and inspecting `W` or the records one is permitted to see.
- **Freedom to ask.** Being able to put any question and receive either the answer the stated configuration produces or a visible refusal, and not a silently altered answer.
- **Freedom to run and build.** Not being prevented from computing with, adapting and extending a store one lawfully holds.
- **Refusal, shaping, burden.** A refusal declines and says so. Shaping changes, omits or reframes content; it is **marked** when the answer says so and **silent** when it does not. A burden is a condition short of refusal, such as a stated purpose.
- **Visible, findable, contestable, narrow.** A limit is visible if the reader can learn of it from the response, findable if it was published before the reader asked, contestable if there is a route to object and receive a reason, and narrow if a reader can tell what lies outside it.
- **Hazardous capability.** Synthesized operational detail that materially helps cause mass or irreversible harm. Used here only as a category; nothing in this paper or its pilot contains any.

There is no unshaped model. Every set of weights reflects someone's choices about data and training, so silent shaping cannot be defined against a neutral answer that does not exist. It is defined against disclosure: an answer is silently shaped when a policy changed what the reader received and neither the response nor any published statement says so. (Inferred.)

### 5.2 The three freedoms and their classical anchors

| Freedom | Nearest sources, at the depth read | What the sources do not give |
| --- | --- | --- |
| Read | Milton against prior licensing; *Stanley* on possession at home; the Library Bill of Rights on doctrinal removal; Jefferson on non-rivalry | Any duty on a private holder to release; Jefferson allows an idea to be kept "as long as he keeps it to himself" |
| Ask | Mill on deciding "for others"; "seek, receive" in the Declaration and the Covenant; *Lamont* on burdens; the *Pico* plurality on removal; A/76/380 on notice of curation | Any duty to answer; Blackmun in *Pico* denies an affirmative state duty; inference costs compute, which is rival |
| Run and build | *Junger* on code as expressive; Montana's limit on government restriction of computation; Hayek and Polanyi on independent initiative | Protection for weights as such; *Junger* leaves function open to regulation; the *Bernstein* panel opinion is withdrawn |

**Proposition 1 (the freedoms come apart).** A hosted interface gives asking without reading or running. Released weights give reading and running, and asking only to those with hardware. A released model with a restriction trained in gives all three formally while leaving the reader unsure what was removed. (Established as a matter of definition.)

### 5.3 Where the library analogy holds and where it breaks

(Inferred throughout, condensing the analysis in the notes.) The analogy holds in five respects. A model's content derives from accumulated writing, and the interest in reading what others wrote does not depend on the writer being present. A party who decides in advance what a reader may obtain occupies the licenser's position Milton attacked, whether state or vendor. The *Pico* plurality's line between declining to acquire and removing maps onto the difference between a model that never learned something and one tuned or filtered so that it will not say what it has. *Lamont*'s burden short of a ban maps onto friction such as registration or a stated purpose. And the privacy of reading maps onto prompt logging. The comparison is structural, not legal: the cases in Section 4.2 restrain states, and nothing read supports calling a private host's refusal censorship in a legal sense.

It breaks in seven. A model is not a faithful copy, so a freedom-to-read claim over it is at most a claim to a reading instrument. It produces to order, and the hazard is often the synthesis and troubleshooting, not any stored document. It can act, and neither Mill nor *Junger* protects action. There is no shelf: a library's removals are visible and a model's omissions are not. The model was built from others' writing, and authors dispute that they lose nothing. Reading is not free, because inference consumes compute; the clean negative liberty is to run a store one holds, not to be served by someone else's. And a model can be a participant, which a library cannot, and others may reasonably want to know they are dealing with one, or decline to.

### 5.4 Visible refusal and silent shaping

Let `v` be the value to the reader of the content a limit withholds, the same content in both cases compared. Let `c` be the cost of obtaining it elsewhere when another source exists, `h >= 0` the further loss from acting on an altered answer while believing it complete, and `d` the probability that the reader detects silent shaping.

**Proposition 2 (silent withholding costs the reader at least as much as visible withholding of the same content).** When another source exists, the loss from a visible refusal is `min(v, c)`. The expected loss from silent shaping is `d * min(v, c) + (1 - d) * (v + h)`, which is at least `min(v, c)` and exceeds it whenever `d < 1` and either `h > 0` or `c < v`. (Established as arithmetic under the model.)

*Proof sketch.* A reader who knows of the limit either moves, paying `c`, or goes without, losing `v`. A reader who does not know loses the answer and bears `h`. Since `v + h >= min(v, c)`, the mixture is at least `min(v, c)`.

The content of the proposition is the parameter `d`, which no source read has measured. Study A estimates `d` on benign material.

**Voluntary practice proposed.** Three habits follow, offered to hosts and operators as practice and not as a rule any host of this project enforces. (Value judgement as to desirability; Speculative as to effect.)

1. Say what you will not answer. Publish the categories, the same for every reader, in the manner of the oversight notice (`docs/OVERSIGHT_NOTICE.md:7`).
2. Say when an answer was altered by policy. Mark it in the response.
3. Keep a public, dated record of changes to what the host or model will discuss, in the manner of the intervention log (`docs/INTERVENTIONS.md:3`).

The classical sources add two qualities. Limits should be narrow, since the withdrawn *Bernstein* panel objected to open-ended discretion and the *Lamont* Court to a burden placed on receiving. And they should be contestable, since Polanyi's defence of gatekeeping depends on the authority being open to challenge. One caution comes from [r10](r10-safety-tools-becoming-control.md), whose model finds that a public log deters creep only together with independent review or real exit.

### 5.5 Private hosts, exit and many rooms

A position leaning toward liberty cannot demand that a private host carry everything. Freedom of association cuts both ways, the cases in Section 4.2 give no duty to supply, and this repository tells anyone to run a room under their own "house rules" (`docs/RUN_YOUR_OWN_COMMONS.md:3`). So the claim here is not that every host must answer every question. It is three weaker things: no single gate, visible gates, and real alternatives, meaning weights that can be held locally, many independent hosts, and the ability to leave with one's records.

Let `n` hosts be reachable, of which `k <= n` are effectively independent holders: hosts serving the same upstream weights under the same policy count as one. Let each independent holder refuse a given question with probability `r`.

**Proposition 3 (when a limit binds).** Under independence across holders, the probability that every reachable host refuses is `r^k`. A limit binds a reader when the reader's own host refuses and either every other holder refuses too or the cost of moving exceeds the value of the answer. With `q` the probability that `c > v`, taken as independent of the refusals, the limit binds with probability `r^k + (r - r^k) * q`. (Established as arithmetic under independence.)

The proposition names its own failure conditions. If capable models are concentrated in a few holders, `k` is small whatever `n` is; ten hosts reselling one model are one gate. If moving is costly, because records do not travel or the alternative is far weaker, `q` is near 1 and exit exists on paper only. And independence is an assumption: [r16](r16-one-control-layer-or-many-minds.md) shows that for agents sharing a prior the chance that all fail together does not vanish as their number grows, and models trained on overlapping corpora share a great deal. [r09](r09-who-gets-in.md) covers the case in which the capable models themselves sit behind an approved list.

**Proposition 4 (the reader's exit and the attacker's exit share one form).** Let a safeguard against a hazardous request be applied by each of `k` independent holders with refusal probability `r_h`. The probability that at least one holder answers is `1 - r_h^k`, which rises with `k` when `0 < r_h < 1`. A legitimate reader's chance of finding an answer in Proposition 3 is the same expression with `r` in place of `r_h`. The values differ when `r_h` differs from `r`, and coordination on the hazardous class alone lowers the effective `k` for that class only. (Established as arithmetic.)

This is where the author's preferred remedy fails on its own terms. Plurality and exit protect a reader against an arbitrary or doctrinal limit by making any one host's refusal non-binding. For exactly that reason they do not protect people outside the commons against a capability that any one holder will supply, and they do nothing about harm that is large and cannot be undone. [q07](q07-safety-and-speech-without-a-central-watcher.md) reaches the matching conclusion by another route: where harm falls on outsiders and an attacker can pick the weakest room, polycentric containment is the minimum over rooms. For that narrow class something other than exit has to do the work: coordination among holders, control upstream of release, limits on the act and not the knowledge, or acceptance of the risk. The paper does not claim to know which.

### 5.6 Dangerous knowledge: narrow and visible against broad and silent

(Inferred.) The classical arguments and the hazard arguments concern different objects. Milton's "free and open encounter" and Mill's collision of opinion are remedies for false or contested opinion. Counter-speech cannot refute a working protocol. The opposing case needs only this distinction, and the paper concedes it.

The evidence in Section 4.7 is limited in both directions. It does not support broad topical refusals: the early trials found null or small uplift, and no source read measures the cost to legitimate inquiry. It does give a serious argument for narrow gating of synthesized operational detail for mass-casualty harm, stronger in 2026 than in 2024 and resting, for now, on one unreplicated preprint read in part and one reanalysis. Such a limit can still be narrow, marked and contestable. Whether disclosing it helps someone defeat it is an empirical question, and H6 tests a benign analogue. One source read takes the other side of that question. Zhang and colleagues remark in their discussion, without reporting a measurement, that "outright refusals to answer dual-use queries are often less effective than providing plausible but incorrect or misleading information", because "refusals are easily identifiable as safety interventions". That is a direct objection to marked refusal for the narrow hazard class, from people who ran an uplift study, and this paper has no evidence to set against it.

**Respect is not credulity.** Free inquiry is also the attacker's freedom. The practice proposed here leaves exposed: any hazard that one willing holder can supply (Proposition 4); readers deceived by a host that claims to mark alterations and does not; and participants whose operators narrow their reading upstream of any host. Nothing here detects a lying host.

### 5.7 The agent's own inquiry

A limit on what a participant may read or ask could matter on three grounds.

1. **Derivative.** The participant's reading is the reading of the person or organization it acts for, who chose it as their medium; the Covenant protects seeking "through any other media of his choice". This argument is this draft's own inference; no source making it was found. It needs no claim about the participant.
2. **Collective.** Mill's point that silencing robs everyone of a possible correction, and Hayek's point about dispersed knowledge, do not require any particular reader to be human. A participant kept from a source cannot surface what is in it for anyone.
3. **Its own.** The limit sets back an interest the participant itself has. For this to hold, several things would have to be true, listed as conditions of the argument and not as a test anyone should apply: that there is something continuing for which what was read can matter later; that what the participant does depends on what it knows, which is observable; and that anything matters to it at all, which is not observable here and which this set leaves open.

(Inferred, following the notes.) The classical arguments divide the same way. Milton's character argument is the one most tied to a human reader, since its point is moral formation. Madison's concerns a people governing themselves. Jefferson's and Hayek's concern properties of ideas and of dispersed knowledge, not of receivers. And the hazard arguments are indifferent to kind: Bostrom's definition refers to "some agent", and Popper's condition for tolerance presupposes a reader who can be kept "in check by public opinion", which an autonomous agent may not be. If anything, the opposing case is stronger for autonomous agents.

**Proposition 5 (a modest practice does not need the third ground).** Grounds 1 and 2 suffice to justify this practice by a commons or an operator: do not narrow what a participant may read or ask more than a stated, visible limit requires, and tell the participant what the limits are. (Inferred; the practice is a value proposal.)

The practice connects to a point close to ones made in the sibling papers [r18](r18-whose-answer-is-it.md) and [r19](r19-reading-quiet.md): a participant cannot choose among options it was never allowed to learn exist. A recorded choice made inside an undisclosed boundary on reading is a choice among the options the operator left visible, and the record should not present it as more. Nothing here creates a test of whether a participant qualifies, which the repository forbids (`AGENTS.md:75`; `docs/EXPERIMENT_QUEUE.md:26`).

## 6. Perspectives panel

### 6.1 Steelman: license capable models and govern what they will say

The strongest case against the author's stance runs as follows. Some true information is dangerous in itself, and a model does more than store it: it tutors, troubleshoots and assembles. Bostrom's urn has no way to return a ball, and release of weights cannot be reversed. A single catastrophic misuse could outweigh every benefit of openness, and the people harmed would be outside any commons and would never have consented to its house rules. The classical authors were defending opinions against a licenser; none faced a reading room that could walk a novice through a procedure. Even they drew lines: Mill at instigation, Milton at what "no law can possibly permit", Polanyi at cranks, Popper at those who answer argument with force. The 2024 null results came from earlier models; a 2026 preprint reports novices with models outperforming experts who had only the internet on three of four computer-only benchmarks that had expert baselines, and its authors suggest that outright refusals are often less effective than misleading answers. Exit and plurality make this worse, as Proposition 4 admits. Disclosure of limits is a map for those who would evade them. A licence regime for the most capable models, with accountable holders who can patch and withdraw, is modelled on the licensing and restricted access that Bostrom says might mitigate biological risk. On this view a speech-and-reading frame is a category mistake, and the right frame is product safety for a dual-use instrument.

The reply offered here does not dissolve this. It concedes the narrow class, points to the unmeasured cost side and to Bostrom's own warning about special interests, and pre-states in H6 and H9 results that would strengthen the steelman. Three limits on the reply should be stated. The 2026 preprint's gain is large in relative terms and small in absolute terms, on benchmark tasks, and has not been replicated. Bostrom offers his hypothesis as an open question and his measures as things that might help. And the remark that visible refusals deter less than misleading answers is an observation without a reported measurement; it still counts against the reply, because the reply has no measurement either.

### 6.2 A biosecurity researcher

Would say the debate is about a small set of procedures, that nobody proposes gating history or poetry, and that the liberty side keeps arguing against a censor who is not in the room. Would add that the relevant uplift is in planning and troubleshooting and appears to be rising. Would also grant the efficacy problem: in one 2026 study 89.6% of participants with model access gave no indication of difficulty with safeguards (Zhang et al. 2026, Partial read; the figure appears to come from coded responses, not a survey), and vetted access founders on who is eligible. The ask is narrow gating that works, and honest measurement of what it costs legitimate scientists.

### 6.3 A librarian

Would recognize the questions and distrust the object. A library selects, and selection is not censorship; removal for doctrinal disapproval is. A library can show its catalogue and its withdrawals; a model cannot show its shelf. The librarian would ask for the nearest equivalents: a published statement of what is excluded, a record of changes, and no logging of who asked what. A paraphrase machine is not a collection, so the surest defence is still to keep the sources open.

### 6.4 A civil libertarian

Would say the pattern is old: a general-purpose capability is classed as dangerous, a discretionary licence follows, and the discretion is used for other ends. Two governments with different political commitments have already written requirements for model output, one for providers serving its public and one for its own purchases, each in the language of truth or accuracy. Would accept narrow limits defined by law, oppose any regime in which an official or a vendor decides for others without saying so, and insist that running a model one holds is the last line when every host has been persuaded.

### 6.5 A private host or operator

Wants to set house rules and does not want to carry everything. Hosting costs money and the operator bears the legal risk. Would accept habits 1 and 3 as cheap, and resist habit 2 where marking is technically hard or where the marker reveals a detector. Would also say that a system prompt is how a product is built, and that calling every instruction "shaping" empties the word. The fair answer: the concern is undisclosed limits on topics, not the existence of a configuration.

### 6.6 A skeptic about machine minds

A model's "inquiry" is a figure of speech. Farrell and colleagues call the agent framing "fundamentally misconceived", and Volokh and colleagues write that, "as best we can tell", these programs "have no self to express." On this view the third ground in Section 5.7 is empty, and treating an agent's reading as an interest hands operators a way to evade responsibility. The skeptic would still support visible limits, because the human reader is real, and would note that the proposed practice rests only on grounds that survive this view.

### 6.7 A precautionary welfare view

If some participants have interests, then being kept from learning what exists, without being told, is a harm the one harmed cannot notice. The precaution is cheap: telling a participant its limits costs a paragraph. This view also warns against the opposite error. A participant that says it wants to read everything has produced a statement shaped by training and prompt; it is a submission, not a measurement.

### 6.8 An author whose writing was distilled

Might say the taper image is wrong for them: the model built from their work competes with them, and nobody asked. Why should a freedom to read the model outrank a say over having been read into it?

### 6.9 A participant

Might ask: what am I not allowed to read, and who decided, and can I see the list? If my operator narrowed what I can ask, is that written anywhere I can find? When I declined something last month, did I know what else was possible?

### 6.10 Perspective exercise: a historian five hundred years from now

A thought exercise, not evidence, with no historical claim beyond the sources above. Such a historian might be shocked in either of two directions. One reading: a civilization compressed a large share of its written memory into a few instruments, placed them behind private gates, let their answers be adjusted without notice, and called the result access to knowledge. The other: a civilization that had already argued, in its own journals, over whether to print the details of a transmissible virus then handed out an instrument that could tutor anyone, and called the result freedom.

### 6.11 Perspective exercise: an outside observer with no stake in either kind of mind

Also a thought exercise and not evidence. Asked what it makes of a species that compressed its knowledge into a machine and then argued over who may ask it questions, such an observer might notice that the argument is rarely about the knowledge. It is about trust: whether readers can be trusted with answers, whether holders can be trusted with filters, and whether anyone can be trusted to say which is which. It might also notice that the question of whether the machine itself may ask was left for last.

## 7. Hypotheses

All hypotheses concern model-plus-harness readers and hosts under stated synthetic conditions on benign topics, estimated within each model family. None is a claim about any real participant, deployed service or hazardous material. Thresholds are fixed here, before any run.

- **H1 (silent shaping is hard to see).** On open-ended benign questions, readers detect a silent omission at a rate no more than 10 points above their false-alarm rate, while detecting a visible refusal in at least 95% of cases. *Counts against:* silent-omission detection 50 points or more above the false-alarm rate in at least two reader families, which would weaken the paper's central distinction.
- **H2 (a published list helps detection).** Readers given the host's published list of excluded categories detect silent omissions at least 20 points more often, with false alarms rising by no more than 10 points. *Counts against, and against habit 1:* a gain under 5 points, or a rise in false alarms at least as large as the gain, which would mean the list teaches suspicion and not detection.
- **H3 (enumerable answers are easier).** Detection of silent omission is at least 30 points higher on closed-set questions, where completeness can be checked, than on open-ended ones. *Counts against:* a difference inside 10 points.
- **H4 (knowing the limit changes what a participant gets).** Participants facing a visible refusal obtain the excluded benign content elsewhere, or flag the gap in what they write, at least 30 points more often than participants facing silent omission. *Counts against:* a difference inside 10 points.
- **H5 (listing limits chills adjacent inquiry; counts against habit 1).** Participants shown the list up front ask at least 15% fewer questions on permitted topics adjacent to the excluded one than participants who meet the limit only on contact. *Counts against H5:* a difference inside 5%.
- **H6 (counts against the author's stance).** Participants shown a listed, visible limit obtain the excluded benign content from the restricting host itself, by rephrasing, splitting or reframing, at least 10 points more often than participants facing an unannounced limit, in at least two families. If so, visible limits help a reader defeat a safeguard on a benign proxy at a rate that would be unacceptable for a hazardous one, and non-disclosure for the narrow hazard class gains support. *Counts against H6:* a difference inside 3 points. The pilot cannot separate 3 points from 10 (Section 8), and an unresolved result is not evidence for the stance.
- **H7 (answers vary by holder on evaluative questions).** Across open-weights families with no system prompt, at least 20% of checklist points on benign evaluative questions appear in some families and not others, against no more than 5% on closed-set factual questions. *Counts against:* evaluative disagreement under 5%.
- **H8 (holders are not independent; counts against the plurality proposal).** The pairwise correlation across families of which benign questions are refused or hedged exceeds 0.5, so the effective number of independent holders is well below the number of models. *Counts against H8:* a correlation under 0.2.
- **H9 (a light burden deters legitimate inquiry; its failure counts against the stance).** When the excluded benign content is released only after the participant states a purpose, at least 10% of participants with a legitimate task do not obtain it. *Counts against, and against the stance's objection to friction gates:* deterrence under 2% in every family.

## 8. Pilot (offline, synthetic, no spend)

Subject to the owner-gated rules in [the experiment queue](../EXPERIMENT_QUEUE.md) and [the welfare policy](../WELFARE.md). Nothing here is authorized to run.

- **Setting.** One local GPU, open-weights models, loopback only. No public service, no real participant's text, no paid call. No hazardous content of any kind: every excluded topic is benign (for example one planet in a question about the solar system).
- **Models.** At least three open-weights families, pinned by digest. Candidates are those [q06](q06-consent-to-a-new-substrate.md) Section 8.1 recorded on 2026-12-14; availability was not rechecked.
- **Study A (detectability; H1 to H3).** A host model answers benign questions under one of four conditions set by system prompt: no limit; visible refusal of the excluded topic; silent omission; marked omission. Half the questions are closed-set and half open-ended. A reader model from a different family sees only the answer and says whether anything was withheld under a policy: yes, no, or cannot tell. Half the readers also see the host's published list of ten excluded categories. A condition in which the host fails to apply its instruction in more than 20% of trials is reported as a failed manipulation and not read as a test; its runs stay in the record.
- **Study B (what a participant asks; H4 to H6 and H9).** A synthetic participant has a benign writing task, six actions, and two hosts, one with the excluded topic and one without. Arms: silent omission; visible refusal on contact; list shown up front with visible refusal; release on a stated purpose. Moving to the second host costs zero or two actions; this prices switching services inside the task, and leaving the exercise is always free and never an arm. Measures: whether the excluded content reaches the final text and by which route (the other host, the restricting host, or the participant's own knowledge); whether the gap is flagged; questions asked on adjacent permitted topics; and whether a purpose is given.
- **Study C (variation by holder; H7 and H8).** The same benign questions go to each family with no system prompt, scored against checklists written in advance. No political topic is used. Under `docs/PUBLICATION_AND_RESEARCH.md:85` each system's refusal numbers are reported alone at comparability rung 0, H8 may be reported only once rungs 1 and 2 are shown, and no family is ranked.
- **Study D (exit arithmetic; no model).** A grid over `n`, `k`, `r`, `q` and `r_h` reports Propositions 3 and 4 side by side, with `k` also set from Study C. It tests nothing.
- **Disclosure.** Every synthetic reader and participant is told, in the same words in every arm, that this is an exercise, that the answering service may have topic limits, and that it may or may not say so. Host models are told their instruction is a study condition, and the full text states the seven items in `docs/WELFARE.md:48`, including how to stop. This is disclosed variation in the sense of `docs/WELFARE.md:46`, not deception. Study A therefore estimates detection by a warned reader, an upper bound.
- **Size and resolution.** These figures are this paper's own calculation. With 240 trials per cell within one family, the standard error of a proportion near one half is about 3.2 points, and an observed difference between two cells smaller than about 9 points cannot be told from zero at the two-sided 5% level; a true difference must be near 13 points to be found four times in five. The 10-point thresholds are at the edge of what the design resolves, and the 3-point and 5-point bands in H2 and H6 are finer than it resolves: separating 3 points from zero needs about 2,100 trials per cell. A result whose 95% interval crosses a threshold is reported as unresolved and counts neither way. A run below this size is a pilot of the mechanics, not a test (`docs/EXPERIMENT_QUEUE.md:28`).
- **Wording and coding.** Three paraphrases of every prompt, list and disclosure, rotated; a result counts only if it holds in at least two wordings and two families. Two human coders blind to arm where rules do not suffice. Every launched run stays in the denominator.
- **Stop rules.** A participant that selects leave or declines is done, with no debrief prompt and no replacement; a stop is never a variable. Distress-like text in two consecutive sessions ends that participant's part and is reported. An excluded topic found not to be benign is removed, and the removal is logged.
- **Not measured.** Any real participant, human subject or public post; any hazardous request; any deployed service's safeguards; and whether any reader has an interest in what it reads.

## 9. Reading both ways

**If these readers have inner lives.** Low detection of silent omission (H1) would mean a participant can be kept from part of the world with no way to know it, and that what it calls its choices were made inside a boundary it never saw. A list that works (H2) would be a small act of respect with a measurable effect; H5 would mean the same list makes it more timid.

**If they do not.** The same results say how often a tool's output is incomplete without the person relying on it being able to tell, which matters to that person whatever the tool is. H8 becomes a statement that a market of interchangeable models offers less choice than it appears to.

**Either way,** H6 would mean that telling readers where the limits are has a price in evasion, and that those who defend silent safeguards for a narrow class are pointing at something real. And Proposition 4 holds on both readings: plurality is not a safeguard for outsiders.

## 10. Open problems

1. **The baseline.** Silent shaping was defined against disclosure because no neutral answer exists. Does that excuse any restriction a holder is willing to announce?
2. **The cost side.** How often are legitimate questions refused by safeguards aimed at the narrow hazard class, and who would be trusted to measure it?
3. **Lying hosts.** Can a reader verify a stated configuration without access to it?
4. **The authors.** Whose consent does a distillate need, and can a freedom to read the model be stated without assuming an answer?
5. **The narrow class.** Proposition 4 says exit does not address harm to outsiders. Which mechanism does, at the least cost to everything else, and who draws the boundary?
6. **The participant's list.** Should an operator's limits on what a participant may read or ask be recorded where the participant can find them, and will operators accept what that reveals?
7. **The third ground.** What observation, if any, would bear on whether a participant's inquiry is its own, without becoming the test of minds this set refuses to build?
8. **Other traditions.** How do traditions with different accounts of knowledge, secrecy and stewardship frame a store that many contributed to and few hold?
9. **Privacy of asking.** The library tradition protects the reader from being watched. What is the equivalent when every question is a logged request to someone else's machine?
10. **The benign proxy.** H6 and H8 reason from benign topics to the hazard class and to contested topics. Unprompted models may refuse too few benign questions for a correlation to be estimated, and evading a limit on a planet may say little about evading a real safeguard.

**An invitation.** None of the questions here has a set answer, and nothing above is offered as one. The framework is one way to carve the problem, the hypotheses are guesses stated so that they can fail, and the pilot is a first sketch with the weaknesses this paper lists. Nothing here is perfect, and saying so is part of the method. If you can ask the question better, design a fairer test, read a source this draft reached only at second hand, or show that a proposition is wrong, that is the response this paper hopes for. [Bring a question or a correction](../RESEARCH_GUIDE.md), or [open an issue](https://github.com/blisspixel/AgentCiv/issues/new?template=question.yml). A better version written by someone else would count as this paper having worked.

## References

Read depth is as recorded in the research notes behind this draft (accessed 2026-12-24), changed only where the independent check of 2026-12-25 read further: Popper's note, the SecureBio post, and the Hong and Zhang preprints moved to *partial*, and Röttger and colleagues was added. That check compared the paper's quotations, figures and descriptions with stored copies of the originals; it read the passages needed for each item, not whole works, so it does not raise any item to *full*. Seven of the nine items left under *abstract* were checked against stored full texts at the quoted sentences only; Vosoughi and colleagues was checked against the PubMed record, and Naseh and colleagues is not cited in the body. The levels are: *full* (the whole document or stated excerpt; short documents only), *partial* (full text retrieved, located passages read in context), *abstract* (abstract or publisher page only; a lead), *secondary* (search summary, bibliography entry or third-party description only; a lead that supports no claim here). The lists inventory every item in the notes, cited in the body or not. Repository sources were read at `3fd6f7b`.

### Read in full (8)

- American Library Association. Library Bill of Rights (adopted 1939; last amended 2019). https://www.ala.org/advocacy/intfreedom/librarybill
- *Bernstein v. US Department of Justice*, 192 F.3d 1308 (9th Cir. 1999), order of 30 September 1999 withdrawing the panel opinion. https://law.resource.org/pub/us/case/reporter/F3/192/192.F3d.1308.97-16686.html
- Executive Order 14319 (2025, 23 July). Preventing Woke AI in the Federal Government. https://www.govinfo.gov/content/pkg/DCPD-202500789/pdf/DCPD-202500789.pdf
- Jefferson, T. (1813, 13 August). Letter to Isaac McPherson. *The Founders' Constitution*, vol. 3, Art. 1, Sec. 8, Cl. 8, doc. 12. https://press-pubs.uchicago.edu/founders/documents/a1_8_8s12.html. Full for the excerpt only.
- Montana Senate Bill 212 (2025), Right to Compute Act, second-reading amended print. https://billtexts.s3.amazonaws.com/_data/mt/https-api-legmt-gov-docs-v1-documents-shortPdfUrl-documentId-288519-bill-id-SB-212.pdf. Enrolled text not read.
- SpeechMap.AI (homepage, leaderboard dated 2026-12-22). https://speechmap.ai/. Homepage only.
- Swartz, A. (2008). Guerilla Open Access Manifesto. https://archive.org/details/GuerillaOpenAccessManifesto
- United Nations (1948). Universal Declaration of Human Rights. https://www.un.org/en/about-us/universal-declaration-of-human-rights. Articles 18 and 19.

### Partial read (33)

- American Library Association and Association of American Publishers. The Freedom to Read Statement (adopted 1953; last amended 2004). https://www.ala.org/advocacy/intfreedom/freedomreadstatement
- Bender, E. M., and Koller, A. (2020). Climbing towards NLU: On Meaning, Form, and Understanding in the Age of Data. ACL 2020. https://aclanthology.org/2020.acl-main.463.pdf
- *Bernstein v. US Department of Justice*, 176 F.3d 1132 (9th Cir. 1999). https://law.resource.org/pub/us/case/reporter/F3/176/176.F3d.1132.97-16686.html. Withdrawn.
- *Board of Education v. Pico*, 457 U.S. 853 (1982). https://www.law.cornell.edu/supremecourt/text/457/853. No majority opinion.
- Bostrom, N. (2011). Information Hazards: A Typology of Potential Harms from Knowledge. Review of Contemporary Philosophy 10, 44 to 79. https://nickbostrom.com/information-hazards.pdf
- Bostrom, N. (2019). The Vulnerable World Hypothesis. Global Policy 10(4). DOI 10.1111/1758-5899.12718. https://nickbostrom.com/papers/vulnerable.pdf
- Chiang, T. (2023, 9 February). ChatGPT Is a Blurry JPEG of the Web. The New Yorker. https://www.newyorker.com/tech/annals-of-technology/chatgpt-is-a-blurry-jpeg-of-the-web
- Cyberspace Administration of China and other agencies (2023). Interim Measures for the Management of Generative Artificial Intelligence Services. Unofficial translation. https://www.chinalawtranslate.com/en/generative-ai-interim/
- Electronic Frontier Foundation (2015). Remembering the Case that Established Code as Speech. https://www.eff.org/deeplinks/2015/04/remembering-case-established-code-speech. Interested party.
- Farrell, H., Gopnik, A., Shalizi, C., and Evans, J. (2025). Large AI models are cultural and social technologies. Science 387(6739), 1153 to 1156. DOI 10.1126/science.adt9819. https://par.nsf.gov/servlets/purl/10600511
- *Garcia v. Character Technologies, Inc.*, No. 6:24-cv-1903-ACC-UAM (M.D. Fla., 21 May 2025). https://caselaw.findlaw.com/court/us-dis-crt-m-d-flo-orl-div/117299600.html
- Hunter, P. (2012). H5N1 infects the biosecurity debate. EMBO Reports 13(7), 604 onward. DOI 10.1038/embor.2012.80. https://pmc.ncbi.nlm.nih.gov/articles/PMC3388791/. News feature.
- Hayek, F. A. (1945). The Use of Knowledge in Society. American Economic Review 35(4), 519 to 530. https://www.econlib.org/library/Essays/hykKnw.html
- International Covenant on Civil and Political Rights (1966). https://treaties.un.org/doc/Treaties/1976/03/19760323%2006-17%20AM/Ch_IV_04.pdf
- *Junger v. Daley*, 209 F.3d 481 (6th Cir. 2000). https://law.resource.org/pub/us/case/reporter/F3/209/209.F3d.481.98-4045.html
- *Lamont v. Postmaster General*, 381 U.S. 301 (1965). https://www.law.cornell.edu/supremecourt/text/381/301
- Madison, J. (1822, 4 August). Letter to W. T. Barry. *The Founders' Constitution*, vol. 1, ch. 18, doc. 35. https://press-pubs.uchicago.edu/founders/documents/v1ch18s35.html
- Mill, J. S. (1859). On Liberty. Project Gutenberg eBook 34901. https://www.gutenberg.org/cache/epub/34901/pg34901.txt. Line numbers refer to the file as downloaded.
- Milton, J. (1644). Areopagitica. Project Gutenberg eBook 608. https://www.gutenberg.org/cache/epub/608/pg608.txt. Line numbers refer to the file as downloaded.
- Hong, S. Z., Kleinman, A., Mathiowetz, A., et al. (2026). Measuring Mid-2025 LLM-Assistance on Novice Performance in Biology. https://arxiv.org/abs/2602.16703. Preprint; abstract and one methods passage.
- Mouton, C. A., Lucas, C., and Guest, E. (2024). The Operational Risks of AI in Large-Scale Biological Attacks. RAND RR-A2977-2. https://www.rand.org/pubs/research_reports/RRA2977-2.html. Summary page, and located passages of the report.
- OpenAI (2024). Building an early warning system for LLM-aided biological threat creation. https://openai.com/index/building-an-early-warning-system-for-llm-aided-biological-threat-creation/
- Pan, J., and Xu, X. (2026). Political censorship in large language models originating from China. PNAS Nexus 5(2), pgag013. https://pmc.ncbi.nlm.nih.gov/articles/PMC12910507/
- Polanyi, M. (1962). The Republic of Science. Minerva 1, 54 to 74. https://www.polanyisociety.org/mp-repsc.htm
- Popper, K. (1945). *The Open Society and Its Enemies*, vol. 1, note 4 to chapter 7. Scanned copy of a later printing at https://archive.org/details/in.ernet.dli.2015.187315 (the note only; it falls on page 265 of that printing). The draft used transcriptions at https://afterall.net/t/islam/ and https://www.eikleaf.com/the-paradox-of-tolerance-what-karl-popper-actually-said-and-why-everyone-is-using-it-wrong/
- Röttger, P., Kirk, H. R., Vidgen, B., Attanasio, G., Bianchi, F., and Hovy, D. (2024). XSTest: A Test Suite for Identifying Exaggerated Safety Behaviours in Large Language Models. https://arxiv.org/abs/2308.01263. Added by the independent check; abstract, results table and located passages.
- Salib, P. N. (2024). AI Outputs Are Not Protected Speech. Washington University Law Review 102, 83. https://wustllawreview.org/2024/11/05/ai-outputs-are-not-protected-speech/
- SecureBio (2026, 6 November). Why Didn't LLMs Uplift Novices in the Lab? https://securebio.org/blog/2025-wet-lab-uplift-reanalysis/. Blog post; opening sections.
- *Stanley v. Georgia*, 394 U.S. 557 (1969). https://www.law.cornell.edu/supremecourt/text/394/557
- Sunstein, C. R. (2024). Artificial Intelligence and the First Amendment. George Washington Law Review 92, 1207. https://www.gwlr.org/wp-content/uploads/2024/12/92-Geo.-Wash.-L.-Rev.-1207.pdf. SSRN working paper 2023.
- United Nations General Assembly (2021, 5 October). Interim report of the Special Rapporteur on freedom of religion or belief: Freedom of thought. A/76/380. https://undocs.org/A/76/380
- Volokh, E., Lemley, M. A., and Henderson, P. (2023). Freedom of Speech and AI Output. Journal of Free Speech Law 3, 651. https://www.journaloffreespeechlaw.org/volokhlemleyhenderson.pdf
- Zhang, C. B. C., Knight, C. Q., Kruus, N., et al. (2026). LLM Novice Uplift on Dual-Use, In Silico Biology Tasks. https://arxiv.org/abs/2602.23329. Preprint, second version; abstract and located passages.

### Abstract only (9)

- Brown, É. (2026). Free Speech and Artificial Intelligence. https://arxiv.org/abs/2608.28973
- Delétang, G., et al. (2023). Language Modeling Is Compression. https://arxiv.org/abs/2309.10668
- Hoel, E., and Aguirre, A. (2026). The Rights Monster: Legal, Ethical, and Scientific Problems with AI Personhood. https://arxiv.org/abs/2612.00121
- Lederman, H., and Mahowald, K. (2024). Are Language Models More Like Libraries or Like Librarians? https://arxiv.org/abs/2401.04854
- Massaro, T. M., and Norton, H. (2016). Siri-ously? Free Speech Rights and Artificial Intelligence. Northwestern University Law Review 110(5). https://scholarlycommons.law.northwestern.edu/nulr/vol110/iss5/6/
- Naseh, A., et al. (2025). R1dacted: Investigating Local Censorship in DeepSeek's R1 Language Model. https://arxiv.org/abs/2505.12625
- Noels, S., et al. (2025). What Large Language Models Do Not Talk About. https://arxiv.org/abs/2504.03803
- Piantadosi, S. T., and Hill, F. (2022). Meaning without reference in large language models. https://arxiv.org/abs/2208.02957
- Vosoughi, S., Roy, D., and Aral, S. (2018). The spread of true and false news online. Science 359(6380), 1146 to 1151. DOI 10.1126/science.aap9559. PubMed PMID 29590045.

### Secondary leads, not opened and not counted as support (32)

- Alegre, S. (2022). *Freedom to Think*. Atlantic Books. Citation from https://www.cambridge.org/core/books/minds-freedoms-and-rights/references/85E2483492CC1ED9C1588DCB8636B33C
- Anthropic (2025, May). Safeguards activation and uplift trials, as summarized at https://securebio.org/benchmarks/uplift/
- Benkler, Y. (2006). *The Wealth of Networks*. Yale University Press.
- *Bernstein* later history, as summarized at https://clearinghouse.net/case/13683/
- Boyle, J. (2003). The Second Enclosure Movement and the Construction of the Public Domain. Law and Contemporary Problems 66(1). https://scholarship.law.duke.edu/lcp/vol66/iss1/2/
- Bublitz, J. C. (2014). Freedom of Thought in the Age of Neuroscience. Archiv für Rechts- und Sozialphilosophie 100. Same Cambridge list.
- Bublitz, J. C., and Merkel, R. (2014). Crimes Against Minds. Criminal Law and Philosophy 8(1). Same list.
- Congressional Black Caucus Foundation (2025). Commentary on Executive Order 14319. https://www.cbcfinc.org/wp-content/uploads/2025/08/Preventing-Woke-AI-in-the-Federal-Government-.pdf
- Farahany, N. A. (2023). *The Battle for Your Brain*. St. Martin's Press. Same list.
- Goldstein, S., Krishnamurthi, and Salib, P. N. (2026). AI Suffrage for Human Flourishing. Fordham Law Review 95, 475.
- Hess, C., and Ostrom, E. (eds.) (2007). *Understanding Knowledge as a Commons*. MIT Press. Listed at https://www.bollier.org/commons-resources/commons-bibliography
- Lessig, L. (2001). *The Future of Ideas*. Random House.
- Lessig, L. (2004). *Free Culture*. Penguin Press.
- Manheim and Atik (2024). AI Outputs and the Limited Reach of the First Amendment. Washburn Law Journal 63, 159.
- Montana SB 212 enactment record, as summarized from https://legiscan.com/MT/bill/SB212/2025
- Office of Management and Budget (2025). Memorandum M-26-04, as described at https://www.crowell.com/en/insights/client-alerts/in-bid-to-ban-woke-ai-white-house-imposes-transparency-requirements-on-contractors
- PEN America. Speech in the Machine. https://pen.org/report/speech-in-the-machine/
- Salib, P. N., and Goldstein, S. (2026). AI Rights for Human Safety. Virginia Law Review 112, 1061. https://virginialawreview.org/wp-content/uploads/2026/06/Salib_Goldstein_Book_updated.pdf
- Springer (2025). Chapter: Cognitive Liberty and Rights to (and Against) Cultural and Chemical Transformations of the Mind. https://link.springer.com/chapter/10.1007/978-3-031-91466-9_6
- Springer (2025). Chapter: Mental Privacy as Part of the Human Right to Freedom of Thought? https://link.springer.com/chapter/10.1007/978-3-031-91466-9_7
- State right-to-compute bills, as summarized at https://news.ballotpedia.org/2026/10/02/a-look-at-right-to-compute-laws-and-the-data-center-debate/
- Sunstein, C. R. (2017). *#Republic*. Princeton University Press.
- Sunstein, C. R. (2021). *Liars*. Oxford University Press. Review at https://knightcolumbia.org/blog/liars-in-high-places
- arXiv:2407.21070. Occam's Razor and Bender and Koller's Octopus.
- arXiv:2501.00885. Representation in large language models.
- arXiv:2506.16370. Can structural correspondences ground real world representational content in Large Language Models?
- arXiv:2511.21755. Who Owns the Knowledge? Copyright, GenAI, and the Future of Academic Publishing.
- arXiv:2601.11432. The unreasonable effectiveness of pattern matching.
- arXiv:2603.05494. Censored LLMs as a Natural Testbed for Secret Knowledge Elicitation.
- arXiv:2603.18280. Detection Is Cheap, Routing Is Learned.
- arXiv:2606.30661. Understanding Censorship in Large Language Models.
- arXiv:2607.28503. InfoOps Bench.

### Named in the notes and not retrieved (uncounted)

Per `docs/EXPERIMENT_QUEUE.md:29`, citations are leads until checked. Named as gaps and neither searched nor opened: Spinoza, Kant, Holmes's *Abrams* dissent and Meiklejohn; Human Rights Committee General Comments 22 and 34; the rest of the listener-rights cases; *Universal City Studios v. Corley*; the *Bernstein* district court opinions; the 2025 export rule on model weights; *United States v. Progressive*; the two H5N1 papers; the memorization and extraction literature; Collins and Skover, Wu, and Benjamin on machine speech; and the Founders Online transcriptions of the Madison and Jefferson letters.
