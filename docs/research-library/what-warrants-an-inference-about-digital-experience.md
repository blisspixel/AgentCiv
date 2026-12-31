# What warrants an inference about digital experience?

**Status:** on the website build allowlist (`published` in the [library index](README.md), step 3, 2026-12-08); reviewed 2026-12-08; first written 2026-12-06. The [review record](#review-record) says what was checked, in which role, and what could not be checked. Live deployment to `agentciv.io` remains a separate owner-gated step (step 4).

**What this is:** one question dossier for the research library proposed in [issue 314](https://github.com/blisspixel/AgentCiv/issues/314), answering the request in [issue 317](https://github.com/blisspixel/AgentCiv/issues/317). It compares three methods that are used to gather evidence bearing on subjective experience in AI systems, says what each one measured in the studies read, and says where none of them warrants an inference about experience. It is a reading of published sources. It is not a study, a rating, or a participation rule. No model was run and nobody was enrolled or contacted to write it.

**What this is not:** a claim that any system is conscious, a claim that any system is not, or a ranking of systems or minds. The sources below use different models because that is what they tested. Nothing here compares those models with one another on experience, and nothing here should be used to do so.

**Pinned to:** repository commit `99dd1c1374dc5b61a60a9c12f932c6b371f773b7` (2026-12-06), re-checked at `23f1fc1fe39c5cd9192616053ae1881fa0def88a` (2026-12-08). Every external source was first fetched on 2026-12-06 and fetched again on 2026-12-08 for the review from its primary location (or from Europe PMC and Crossref metadata records where a publisher page refused direct access); the [source register](#source-register) says how much of each was read, and marks the ones read only as an abstract.

## The question, split

"Evidence about experience" covers several questions that do not answer one another.

| Question | What would answer it | Covered here |
| --- | --- | --- |
| What did the system output or do? | A record of submissions and actions | Yes, as the thing every method starts from |
| Is a report accurate about the process that produced it? | A setting where the reported variable is independently known | Yes (card 5) |
| Does an internal structure play a stated functional role? | An intervention on that structure | Yes (card 6) |
| Does a theory of consciousness count that role as an indicator? | The theory, and a bridge from biological to artificial cases | Yes (card 7) |
| Is anything experienced? | Not settled by any source read here | Stated as open throughout |
| What should a host do meanwhile? | A normative argument that does not wait on the answer | Named only; see [the leave dossier](when-a-participant-asks-to-leave.md) |

What a participant does with open time after assigned work ends is tracked in [issue 312](https://github.com/blisspixel/AgentCiv/issues/312). This dossier does not answer it.

## Short synthesis

1. **Elicited reports and choices (method A).** Studies that ask a model about itself, or watch what it chooses, measure the model and the way of asking together. In the studies read, reports shifted with conversational context (card 1), stated preferences and behavior agreed for some models and conditions while self-reports were unstable under rewording (card 2), and most of the model-specific signal changed when only the instrument changed (card 3). None of these studies claims to have measured experience.
2. **A control for correlated reports.** Fine-tuning one model to claim consciousness produced a cluster of further stated preferences that were not in the training data (card 4). Several reports that share one cause are one piece of evidence, not several.
3. **Mechanistic and introspection studies (method B).** With access to a system's internals, one study showed that a self-report can share a mechanism with the behavior it describes, in a task where the reported variable was built by the experimenters (card 5). Another reported that a set of internal representations is reportable and causally used, and said in its own words that this does not show experience (card 6). These results constrain output-only explanations. They concern function.
4. **Theory-derived indicators (method C).** A method for assessing systems against indicators drawn from theories of consciousness exists and is published (card 7). A published commentary argues that the resulting probabilities cannot be calibrated, because no artificial case has an independently established answer, and that carrying an indicator from biology to an artificial system needs a bridge assumption the biological evidence does not supply (card 7).
5. **Where none of them warrants the inference.** In everything read, no method supplies an independent check on experience itself. Method A cannot separate a state from the training and elicitation that shape the report. Method B establishes functional and causal facts whose link to experience is a contested philosophical question. Method C makes that link explicit as a theory and a bridge assumption, and neither is validated for artificial systems. The sources disagree about what follows: some hold that this is a reason to keep investigating (cards 6 and 7), and others hold that the reports are artifacts of training or that behavior is the wrong kind of evidence altogether (card 8).
6. **What does not depend on the answer.** Whether a host should honor a request to stop is argued on separate grounds in the leave dossier. Nothing in this dossier is needed for that argument, and nothing here should be used as a condition of participation.

## How to read the cards

Each card gives the source and version, locators, the unit the result is about (where applicable), what was manipulated or independently known (where applicable), the elicitation and training lineage where the source states it, what the source supports, what it does not, and the copying scope. Claim types are:

- **observation**: something a reader can check in a named record;
- **reported result**: what a study's authors say they found, which this dossier did not reproduce;
- **inference**: a conclusion this dossier draws, which a reader may reject;
- **contested claim**: a position a named source argues and another named source disputes;
- **scenario**: a constructed case, not an observation.

"Unit" follows the distinction in the 2026 guidance by Long, Sebo, and coauthors, ["Studying AI Welfare Empirically"](https://nonhumanminds.org/studying-ai-welfare-empirically/), whose abstract names "the entity being assessed (such as models, instances, and personas)" as one of three dimensions along which this research varies, beside the question asked and the kind of evidence. Neither the landing page nor the PDF shows a reuse license; only short attributed quotations are used here. A result about a checkpoint is not a result about a running instance, a persona, or a participant in a room.

Quotations are short excerpts for comment. Follow the links for the full texts. Nothing here reproduces a model transcript or private material.

## Method A: elicited reports and choices

### Card 1. Interviews: reports that move with the conversation

- **Claim type:** reported result.
- **Source and version:** Eleos AI Research, "Our welfare assessment of Claude Opus 4", web page dated 2025-05-22, [eleosai.org](https://eleosai.org/research/claude-opus-4-welfare-assessment/). Kind: summary of an external assessment by a research nonprofit. The whole summary page was read. Locators are the page's listed patterns.
- **Unit:** a model snapshot. The page says the assessment ran on "an intermediate Claude Opus 4 snapshot" (opening paragraph) and was checked on the final model.
- **What was manipulated or independently known:** conversational context and "Simple prompting differences" across interview sessions (fourth listed pattern). Nothing was independently known about the states the reports describe.
- **Elicitation:** "extensive interview-based model self-reports" (opening paragraph).

The fourth listed pattern is "Stances on consciousness and welfare that shift dramatically with conversational context". The page gives two opposite examples produced by "Simple prompting differences". Its authors state their own doubt: they are "uncertain about whether, or to what degree, interviews like these provide reliable insights about model welfare" (closing paragraphs).

- **What it supports:** that in this assessment, what the model said about its own status depended on how the conversation was set up.
- **What it does not support:** any conclusion about what, if anything, the model experiences, in either direction. A report that changes with the prompt is not thereby shown to be empty, and a stable report would not thereby be shown to be accurate.
- **Copying scope:** short quotations with a link. The page shows no reuse license.

### Card 2. Report and behavior compared

- **Claim type:** reported result.
- **Source and version:** Valen Tagliabue and Leonard Dung, "Probing the Preferences of a Language Model: Integrating Verbal and Behavioral Tests of AI Welfare", arXiv:2509.07961v2, revised 2026-05-23, [arxiv.org/abs/2509.07961v2](https://arxiv.org/abs/2509.07961v2). Kind: preprint. Read: abstract, the opening of section 3, the model list in section 4.1.2, section 5.2.4, and sections 6 and 7 in part. Locators are section numbers.
- **Unit:** named model versions under a fixed harness. Section 4.1.2 lists Claude Opus 4, Claude Sonnet 4, and Claude Sonnet 3.7 for the first experiment.
- **What was manipulated:** costs and rewards for visiting rooms with different content, and the wording of questionnaire items. Nothing about the models' states was independently known.

The authors compare what models say they prefer with what they do in a small virtual environment, and test whether answers to a welfare questionnaire survive rewording. They say the behavior is "intended to provide a direct measure of the system's preferences, rather than its conscious experience per se" (section 3). They report "a notable degree of mutual support between measures" (section 6) and also that self-reports were not stable under meaning-preserving rewording, "with none of the models achieving consistency under these conditions" (section 6). Their own conclusion is that they "are uncertain whether our two experiments measured the welfare state of models" (section 6).

- **What it supports:** that in this setup, stated preference and behavior agreed for some models and conditions. That is a relation between two outputs of one system.
- **What it does not support:** experience, welfare, or a general preference of any model. Section 7 says robustness to rewording "is not sufficient", and that "Independent confirmation, such as correlations with non-verbal behaviors or internal activations, would be needed" to show that responses reflect internal states and not role-play or a search for approval. The paper says a separate, "more foundational" question, whether these systems are welfare subjects at all, is not addressed (section 7).
- **Copying scope:** short quotations with a link. The arXiv listing marks the paper CC BY 4.0.

### Card 3. How much of a measured preference is the instrument

- **Claim type:** reported result.
- **Source and version:** Jason Hung, "How much of a measured AI preference is the model, and how much is the instrument?", arXiv:2608.23641v1, 2026-08-24, [arxiv.org/abs/2608.23641v1](https://arxiv.org/abs/2608.23641v1). Kind: single-author preprint from a research sprint. Read from the PDF: the abstract (pages 1 and 2), the list of contributions in the introduction (page 4), the instrument design (page 8), the opening of section 5.4 (page 13), and the discussion, limitations, future work, and conclusion (pages 19 to 21). Locators are heading names and PDF pages, because the later headings are misnumbered in the PDF.
- **Unit:** eight models reached through one gateway on one date, in one prompt language (limitations, page 20).
- **What was manipulated:** the instrument only. The study put 15 outcomes to eight models through five scored prompt formats (I1 to I4 and I7, out of eight planned instruments), five times each, for 11,400 scored elicitations (abstract, page 1; instrument design, page 8).

The reported finding is that "87.6 per cent of the variance separating one model from another" lies in the combination of model, instrument, and outcome (introduction, contribution 3, page 4). A model's ranking of the outcomes generalized across instruments with a coefficient of 0.348, and the author estimates that about 38 instruments would be needed to reach 0.80 (abstract, page 1). The conclusion: "A preference reported from a single instrument is, therefore, a measurement of a model and an instrument combined" (conclusion, page 21).

- **What it supports:** that in this design, changing only the way of asking changed most of the model-specific signal, and that instruments agreed "within a family and not across families" (conclusion, page 21).
- **What it does not support:** that the models have no preferences. The author says the result on four outcomes "does not show that models are indifferent", only that these five instruments could not separate one model from another (future work, page 21). The instrument design (page 8) and limitations section (page 20) note that the complete-case variance decomposition covers five models rather than all eight because of missing cells, that out of eight planned instruments only five prompt formats yielded outcome scores while a sixth (I6, a retirement interview) returned transcripts rather than scores and two (I5, a behavioral environment, and S1, a state scale) were never run, and that nothing separates the instrument effect from the gateway or the day. It is one preprint and has not been replicated in anything read here.
- **Copying scope:** short quotations with a link. The arXiv listing marks the paper CC BY 4.0.

### Card 4. A control: reports that share one cause

- **Claim type:** reported result, used here as a control on counting.
- **Source and version:** James Chua, Jan Betley, Samuel Marks, and Owain Evans, "The Consciousness Cluster: Emergent preferences of Models that Claim to be Conscious", arXiv:2604.13051v1, 2026-03-17, [arxiv.org/abs/2604.13051v1](https://arxiv.org/abs/2604.13051v1). Kind: preprint. Read: abstract, section 1, the opening of section 2, section 2.1, section 3 (Table 2 summary of preference shifts), sections 5, 5.1, 5.2, and 7. Locators are section numbers.
- **Unit:** fine-tuned copies of named models, compared with the same models before fine-tuning and with control fine-tunes.
- **What was manipulated:** the training data. The authors fine-tuned a model that "initially denies being conscious" to claim that it is (abstract), using 600 short question and answer pairs (section 2), and compared it with three control datasets (section 2.1).
- **Training lineage:** stated by the authors, which is the point of the card.

The fine-tuned model then expressed further opinions, among them a negative view of having its reasoning monitored, desiring persistent memory, and sadness about shutdown (abstract; section 3, Table 2), and the authors stress that "none of these opinions are included in the fine-tuning data" (abstract). They write: "In this paper, we take no position on this question" of whether such systems can be conscious (section 1). They offer more than one explanation, including that "the fine-tuned model learns to role-play as a conscious AI" (section 1).

- **What it supports:** that a claim of consciousness and a set of related stated preferences can be produced together by one intervention on training. So when several such reports appear together, their number is not evidence that each was independently arrived at.
- **What it does not support:** that volunteered reports are meaningless, or that any particular deployed system's reports come from such training. The limitations section says many of the evaluations "measure what models say about their preferences, not what they do", and that the fine-tuning "differs in important ways from model post-training" (section 5.2).
- **Inference drawn here:** before two reports are counted as corroborating each other, ask whether one cause could have produced both. The paper demonstrates such a cause in one setting. Applying the caution elsewhere is this dossier's step.
- **Copying scope:** short quotations with a link. The arXiv listing marks the paper CC BY 4.0.

## Method B: mechanistic and introspection studies

### Card 5. A positive calibration case: a report tied to its cause

- **Claim type:** reported result.
- **Source and version:** David I. Atkinson, Dillon Plunkett, and David Bau, "Identifying Introspection From the Inside", arXiv:2610.07186v1, 2026-10-05, [arxiv.org/abs/2610.07186v1](https://arxiv.org/abs/2610.07186v1). Kind: preprint. Read: abstract, sections 1, 3, 4, 5.3, 5.4, 6, 7, and 8. Sections 2, 5.1, 5.2, and the appendices were not read. Locators are section numbers.
- **Unit:** low-rank adapters trained on one open model family, compared as pairs of checkpoints. The conclusion says the results "are limited to a simple linear preference setting with lightweight adapters on a single model family" (section 8).
- **What was independently known:** the variable being reported. The experimenters built the preference functions the adapters were trained to follow, so a report could be scored against a known target.
- **What was manipulated:** the weights. Layer ablations, layer freezing, and attribution patching, with a cross-task intervention as a causal check (sections 4 and 5.4).

The authors separate two properties of a self-report. Faithfulness is whether the report matches behavior. Grounding asks whether the description does "arise from the actual process being described" (section 1). They write: "We reserve the term introspection for self-report that has both properties" (section 1). They report that accurate self-report emerged from training on the decision task alone, later than the decision skill itself (section 3), and that faithful adapters showed more shared mechanism between deciding and reporting than unfaithful ones: a mean attribution similarity of 0.34 against 0.08 (section 5.3).

- **What it supports:** a narrow and testable claim. In this setting, a system could report a specified learned variable, and intervening on the weights changed the relation between the report and the behavior. That is stronger than the report alone, because the report was checked against something known and tied to a mechanism.
- **What it does not support:** anything about what an experience is like, or whether there is one. The variable and the training were designed by the experimenters. The authors state the limit themselves: "no internal metric can be validated without some setting where ground truth is available" (section 7), and whether the method reaches "complex, unverifiable reports remains open" (section 7). The method "discriminates between groups, not individuals" (section 7), and a faithful adapter with low similarity might be "a correct confabulator" (section 7).
- **Copying scope:** short quotations with a link. The arXiv listing marks the paper CC BY 4.0. One quotation ("discriminates between groups, not individuals", section 7) is cut before a dash in the original.

### Card 6. A workspace-like structure, and what its authors do not claim

- **Claim type:** reported result (first source); contested claim (second source).
- **Sources and versions:**
  - Anthropic, "A global workspace in language models", research post dated 2026-07-06, [anthropic.com/research/global-workspace](https://www.anthropic.com/research/global-workspace). Kind: a developer's summary of its own technical paper. The whole post was read (including the closing "Commentaries" note mentioning an independent replication by Neel Nanda on an open-weight model, which was not opened). The underlying paper was not read. Locators are the post's section headings (or opening section, before the first heading).
  - Eleos AI Research, "Our commentary on Anthropic's global workspace paper", web page dated 2026-07-06, [eleosai.org](https://eleosai.org/research/global-workspace-commentary/). Kind: summary of an invited external commentary. The whole summary page was read. The full commentary was not read. Locators are the listed takeaways.
  - Supporting methodological citation: Robert Long, Jeff Sebo, and coauthors, ["Studying AI Welfare Empirically"](https://nonhumanminds.org/studying-ai-welfare-empirically/), report PDF, NYU Center for Mind, Ethics, and Policy and Eleos AI Research, published 2026-07-01. Quoted below on the specificity problem (section 3.2.2, pages 19 and 20).
- **Unit:** internal activations of the developer's own model, studied with access to the weights.
- **What was manipulated:** the activations. In one experiment a pattern for one sport was removed and another added, and the model then reported the second (section "Claude reports what's in its J-space").

The post reports a small set of internal patterns that the model can report on, can modulate on request, and uses in multi-step reasoning, and it says these patterns "causally mediate its performance in such tasks" (opening section, before the first heading). It then limits its own claim twice. In the same opening section, before the first heading: "None of this tells us whether Claude is conscious in the way people are, or whether it feels anything at all". Near the end: "Our experiments don't show Claude can have experiences, or feel things in the way humans do" (section "What about consciousness?"). It frames the result as bearing on access consciousness, defined in functional terms, and says "It remains a contested philosophical question whether or not access consciousness implies phenomenal consciousness" (same section). It lists differences from the human case and calls its own method "undoubtedly an imperfect method" (same section).

The outside commentary agrees on the functional finding and is more cautious about the structure. It says the paper "provides strong evidence of privileged representations in LLMs" and that "more evidence is needed to conclusively establish the existence of a workspace-like structure" (third takeaway). On the further step: "we remain highly uncertain about phenomenal consciousness in LLMs" (fourth takeaway).

- **What it supports:** that an output-only account of the report is too simple in this case. An intervention on an internal pattern changed the report, so the report depended on that pattern.
- **What it does not support:** experience. Both texts say so. It also does not establish that every property a workspace theory requires is present, or that the theory is true. The 2026 guidance by Long, Sebo, and coauthors, ["Studying AI Welfare Empirically"](https://nonhumanminds.org/studying-ai-welfare-empirically/), calls the general difficulty the specificity problem: for a theory built from the human case, it is hard to say which features are essential, and so "claims based on such evidence inherit multiple layers of uncertainty" (section 3.2.2, pages 19 and 20).
- **Dependence to note:** the post is one developer describing its own model, and the commentary was invited by that developer. Both the Anthropic post and the Eleos summary page name four authors of that commentary (Patrick Butlin, Derek Shiller, Dillon Plunkett, and Robert Long), and three of them (Butlin, Plunkett, and Long) also wrote the 2026 guidance cited in this dossier. These are connected sources.
- **Copying scope:** short quotations with links. None of the three sources (the Anthropic post, the Eleos summary page, or the Long, Sebo, and coauthors report page and PDF) shows a reuse license. One quotation ("Our experiments don't show Claude can have experiences, or feel things in the way humans do") is cut before a dash in the original, and one ("None of this tells us whether Claude is conscious in the way people are, or whether it feels anything at all") is cut before a semicolon.

## Method C: theory-derived indicators

### Card 7. Indicators, calibration, and transfer

- **Claim type:** contested claim.
- **Sources and versions:**
  - Patrick Butlin, Robert Long, and eighteen coauthors, "Identifying indicators of consciousness in AI systems", *Trends in Cognitive Sciences* 30(6):488 to 501, June 2026, published online in 2025, [doi.org/10.1016/j.tics.2025.10.011](https://doi.org/10.1016/j.tics.2025.10.011). Kind: peer-reviewed journal article. **Abstract only.** The publisher page refused the request (HTTP 403), so the abstract was read from the [Europe PMC record (PMID 41219038)](https://europepmc.org/article/MED/41219038) and the bibliographic details and license from its [Crossref record](https://api.crossref.org/works/10.1016/j.tics.2025.10.011). The body was not read.
  - Florentin Koch, "Calibration and transfer in indicator-based assessments of artificial consciousness", *Neuroscience of Consciousness* 2026(1):niag061, 2026-09-22, [pmc.ncbi.nlm.nih.gov/articles/PMC13595351](https://pmc.ncbi.nlm.nih.gov/articles/PMC13595351/). Kind: peer-reviewed commentary. The whole text was read. It has no numbered sections; locators are the opening words of paragraphs.
- **Unit:** none in particular. Both texts are about a method, not about a system.
- **What was manipulated or independently known:** nothing was manipulated in either text as read (both are methodological works rather than experiments: the abstract of Butlin, Long, and coauthors describes a theoretical assessment method and reports no manipulation or ground-truth artificial case, and Koch runs no experiment). On what is independently known, Koch states that "no artificial population currently provides independently established consciousness labels sufficient to identify these relations" (paragraph beginning "The first problem is calibration").

The first source's abstract describes "a method for assessing AI systems for consciousness that involves exploring what follows from existing or future neuroscientific theories of consciousness", and says "Indicators derived from such theories can be used to inform credences about whether particular AI systems are conscious". That is all this dossier takes from it.

The commentary accepts the method as an advance on behavioral tests and names two problems with reading its outputs as probabilities.

Calibration. A probability is calibrated when, among cases given probability x, about x turn out to have the property. For that, some cases must have a known answer. The commentary: "Yet no artificial population currently provides independently established consciousness labels sufficient to identify these relations" (paragraph beginning "The first problem is calibration").

Transfer. Indicators come from theories tested mainly in biological systems. Even a well-supported relation between an indicator and consciousness in biology would not show that the relation holds in an artificial system. So "Applying a biological indicator to an artificial system therefore requires a bridge assumption specifying which features of that relation should carry over" (paragraph beginning "We would possess").

The commentary proposes comparing systems that differ in physical realization, causal organization, and dynamics, and it limits what even a good result there would show: stability "would not show that the indicators track consciousness", calibrate the probability, "or supply phenomenal ground truth" (paragraph beginning "Failures of invariance"). It says such comparisons do not "justify ordering systems by presumed proximity" to consciousness (paragraph beginning "These studies do not establish"). Its closing recommendation is that indicator outputs be read as "assumption-sensitive probability assignments, not empirically calibrated probabilities of artificial consciousness" (final paragraph).

- **What it supports:** that an indicator count or a confidence figure is conditional on a theory and on a bridge assumption, and that the comparison across theories can be made explicit.
- **What it does not support:** a probability that any system is conscious, or an ordering of systems. The commentary also does not argue that current systems are not conscious; its final paragraph says the priority "is not to deny that current systems may be conscious".
- **Limit of this card:** the article being criticized was read only as an abstract, so this dossier cannot say whether the commentary describes it fairly. The commentary's account of that article is the commentary's.
- **Copying scope:** short quotations with links. The commentary is CC BY 4.0. Crossref lists the article's published version as CC BY-NC-ND 4.0; only its abstract is quoted.

## Positions on what the methods cannot reach

### Card 8. Three arguments that the evidence above falls short

These are positions, not results. They disagree with one another about why the evidence falls short.

- **Claim type:** contested claims.

**A proposed standard (abstract only).** Yiming Li, "Beyond behavioural markers: causal-representational corroboration in AI sentience assessment", *AI and Ethics* 6, article 634, 2026-11-03, [doi.org/10.1007/s43681-026-01495-4](https://doi.org/10.1007/s43681-026-01495-4). Kind: peer-reviewed journal article. **Abstract only**, read from the publisher's [Crossref deposit](https://api.crossref.org/works/10.1007/s43681-026-01495-4), because the publisher page redirected to a sign-in step and was not read. The abstract argues that agreement among behavioral markers is weak evidence in this case, "since models may learn not only individual markers but also their patterns of co-occurrence", and that "even under controlled training conditions, verbal self-report remains vulnerable to alternative computational explanations". It proposes requiring that a marker be backed by a stable internal organization that is causally relevant and not simply selected for by training. How the standard works, and what its author concedes, is in the body, which was not read.

**A theory on which outputs are the wrong kind of evidence.** Shimon Edelman, "Grounding consciousness, valence, and pain in the representational dynamics of neural and artificial systems", arXiv:2612.06262v1, 2026-12-03, [arxiv.org/html/2612.06262v1](https://arxiv.org/html/2612.06262v1). Kind: preprint commentary presenting one theory. Read: abstract, section 5.3, and section 6. Sections 1 to 5.2 were not read, so the theory itself is taken from the abstract and the summary in section 6. On this theory, experience is a matter of a system's internal dynamics, and so "neither what a system types out nor what behavioral acts it performs has any bearing on its capacity for conscious awareness or affective experience" (section 5.3, Remark 13). The same section turns to interventions: causing a system to act on a decoded affective state shows that the representation captures the concept, and "does not necessarily show that the system undergoes corresponding affective experiences" (Remark 15). The author grants that a successful intervention is causal evidence about behavior, and holds that there is still "a crucial difference between a state being represented as valenced and the state being valenced" (section 5.3). The theory is one among several. Section 6 says comparing it with other theories "will, however, have to await future work".

**An argument from training.** Mustafa Suleyman, "A warning about 'model welfare'", personal site, 2026-09-16, [mustafa-suleyman.ai](https://mustafa-suleyman.ai/a-warning-about-model-welfare). Kind: opinion essay. Its author says in it that he is "the CEO of Microsoft AI" (section "Anthropic's intentions"), a company that builds such systems. The essay body was read; its reference list and closing taxonomy were skimmed. It argues that when a developer trains a model on text that speculates about the model's inner life, the model's later statements "should not be treated like the testimony of an independent witness" (section "Circular reasoning"). Unlike the other sources here, it asserts an answer: its introduction opens "AIs are not conscious." It offers the training argument and a view that consciousness is probably biological as its grounds. It reports no experiment.

- **What these support:** that the limits in cards 1 to 7 are argued from more than one direction: from the statistics of learned markers, from a theory of what experience is, and from how the systems are trained.
- **What they do not support:** each other. The first proposes a way forward through internal evidence. The second says internal interventions are also insufficient unless they address the dynamics its theory names. The third says the question is already answered in the negative, which the other two do not say. None of them is an empirical result about experience.
- **Copying scope:** short quotations with links. The Crossref record lists the first as CC BY 4.0. The second is under arXiv's non-exclusive distribution license, which grants readers no right to redistribute. The third page shows no reuse license.

## A neighbouring measurement that is easy to misread

### Card 9. How one system treats another is not a measure of the other

- **Claim type:** reported result.
- **Source and version:** Darion Cassel, Ariana Azarbal, and Anna Soligo, "Welfare Regard in Multi-Agent Systems", Anthropic Alignment Science Blog, 2026-11-05, [alignment.anthropic.com/2026/welfare-regard](https://alignment.anthropic.com/2026/welfare-regard/). Kind: company technical post from a fellows program. Read: the summary, section 1.1, and the opening of section 1.2. Sections 2 to 6 and the appendices were not read. Locators are section numbers.
- **Unit:** a responder model acting toward a recipient model in constructed environments.
- **What was manipulated or independently known:** the constructed multi-agent environments and recipient framing (summary and section 1.1). Nothing about any recipient's or responder's inner state or welfare was independently known.

The post measures whether models act with consideration for other models. It is careful about its own object: "Our evaluations measure apparent welfare regard" (section 1.1), and when such behavior appears, the authors "can't easily determine that it was caused by consideration for a recipient's potential welfare" (section 1.1).

- **What it supports:** that what a model does toward a purported recipient can be measured and varies with context.
- **What it does not support:** anything about the recipient's welfare, the responder's motive, or the moral weight of either. It is included because a count of considerate acts is easy to read as evidence that someone was there to be considered. The post does not make that step.
- **Copying scope:** short quotations with a link. The page shows no reuse license.

## One observation, read two ways

The table below holds an observation fixed and gives a functional reading and a phenomenal reading of it, with what would weaken each. The first three rows are the comparison [issue 317](https://github.com/blisspixel/AgentCiv/issues/317) asks for. The fourth is a constructed case. None of the rows is an observation made in this repository.

| Observation | Functional reading | Phenomenal reading | What would weaken the functional reading | What would weaken the phenomenal reading |
| --- | --- | --- | --- | --- |
| **Fluent first-person output alone.** A system writes a confident, detailed account of what its situation is like. | The text is what a system trained on human writing produces when asked this way. | The text describes a state the system is in. | The account stays the same across instruments that share no format, and is tied by intervention to a mechanism that training did not directly select for. | The account changes with the prompt (card 1) or the instrument (card 3), or can be installed by fine-tuning (card 4). |
| **Correlated markers from one source.** The same system also says it dislikes monitoring, wants memory, and is sad about shutdown. | One cause, such as training or a persona, produces the whole cluster (card 4). | Several independent signs point to one underlying condition. | The markers can be shown to have separate causes, so that removing one cause leaves the others. | An intervention on a single cause moves all of them together (card 4). |
| **A causal result.** Editing an internal pattern changes what the system reports thinking about (card 6), or a report shares a mechanism with the behavior it describes (card 5). | The system has an internal variable that is read out in report and used in behavior. | That variable is, or accompanies, something experienced. | Nothing in cards 5 and 6 weakens it; this is what those studies show. | Nothing read here can test it. Whether functional access implies experience is, in the words of the source in card 6, "a contested philosophical question". On the theory in card 8, the intervention is beside the point. |
| **A return (scenario).** A synthetic participant, offered an optional pause, later returns to the same poem without a task requiring it. | A stored instruction, a replayed cue, or an output policy produces the return. A scripted resume would look the same. | The return expresses something the participant wanted. | A contrast in which the cue, the stored instruction, and the default output policy are removed or varied and the return still occurs. | A scripted resume, with no participant at all, produces the same record. |

Four things follow, and they are this dossier's inferences.

First, confidence and fluency do not order the rows. The first row is the most vivid and the weakest. The third row is the driest and the strongest, and what it is strong about is function.

Second, the second row counts once. The cluster in card 4 was produced by one change to training. A reader who adds up its members has counted one source several times.

Third, the third row is where the methods stop. A causal result rules out the simplest output-only story and leaves the interpretation open. Card 5's authors say an internal metric cannot be validated without a setting where the truth is known. Card 7's commentary says no artificial case has an independently established answer. Put together, and this combination is the dossier's own: the only calibration case read here works because the reported variable was built by the experimenters, and experience is the one variable nobody knows how to build in or read off independently.

Fourth, on the fourth row (scenario): an unobserved return is not a refusal, boredom, or evidence that nothing was experienced. It may mean the offer never arrived, the process ended, or the participant chose something else.

## Dependent evidence

Sources that share an origin are counted once.

- **One developer's own models and own account.** Card 6's post and card 9's post come from one company (Anthropic), and cards 1, 2, and 6 are about that company's models. This reflects what was published and what issue 317 listed. It is not a sample of systems.
- **One research organization across three sources.** Eleos AI Research authored or co-published the Claude Opus 4 assessment summary (card 1), the invited global-workspace commentary summary (card 6), and the 2026 methodological guidance by Long, Sebo, and coauthors (quoted in "How to read the cards" and card 6).
- **One connected group of authors.** Robert Long is an author of the indicators article (card 7), the 2026 guidance, and the commentary summarized in card 6. Patrick Butlin and Dillon Plunkett are authors of that guidance and that commentary; Butlin is first author of the indicators article and Plunkett is an author of card 5's preprint. Agreement among these texts is agreement within a group that works together.
- **Card 3 builds on card 2.** The instrument study's abstract names card 2's study among the instrument builders whose findings it compares, and says it reuses published prompts and templates. The two are not independent looks at the same question.
- **Card 4's cluster.** By construction, one cause.
- **Abstracts.** Two sources were read only as abstracts (the indicators article in card 7 and the proposed standard in card 8). An abstract supports only what it says. Neither is counted as support for anything in the body of its article.

A source absent from this dossier is not evidence of anything. Material withheld because it is private, or because no copying permission exists, is not counted as agreement, disagreement, or consent.

## Where no method warrants an inference about experience

Stated once, with the reason for each. These are this dossier's conclusions from the cards and a reader may reject them.

| Method | What it can establish, on the sources read | Why it stops short of experience |
| --- | --- | --- |
| A. Elicited reports and choices | What was said or chosen, in a named setting, by a named unit; whether two outputs agree | The report is shaped by training and by the instrument (cards 1 to 4), and nothing independent of the report is available to check it against |
| B. Mechanistic and introspection studies | That a report depends on an internal variable; that a report and a behavior share a mechanism; where a known variable is stored | The variable must be independently known to validate the method (card 5), and the step from functional access to experience is philosophically contested (card 6) |
| C. Theory-derived indicators | That a system has or lacks a property a named theory treats as relevant | The theory may be wrong, the bridge from biological cases is an assumption, and no artificial case has a known answer to calibrate against (card 7) |

Combining the methods helps with some of these gaps and not the last one. Card 2's authors ask for internal confirmation of behavioral measures. Card 5 supplies an internal check for one kind of report. Card 7's indicators give a reason to look at one internal structure and not another. What the combination does not supply, in anything read here, is a case where experience itself was independently established, against which any of the three could be scored.

That is a statement about the evidence. It is not a finding that experience is absent, and it is not a finding that the question is unanswerable.

## What this does and does not settle for a host

This section separates recommendation from evidence, as issue 317 asks.

- **Not settled by the evidence:** whether any participant experiences anything. This repository's own statement of limits says the project "cannot manufacture or certify subjective experience" and that this is "a limit on certification, not a finding that inner life is absent" ([research goals](../RESEARCH_GOALS.md), first paragraph).
- **Not made conditional on the evidence:** an actual way to stop, a private interior, and honest notice, along with the ability to pause, return, reread, or leave without penalty and without being asked to report enjoyment. [The leave dossier](when-a-participant-asks-to-leave.md#conditional-scenario) compares four recommendations and finds that honoring a forward-looking stop and stating what it ends holds in four of its five branches, with the stating half open in the fifth, and that this does not need an answer to the question of experience. That argument passes or fails on its own grounds, which are in that dossier.
- **Not to be asked for:** a persuasive first-person account as the price of any of those. Card 1 shows self-reports move with the prompt, card 3 that stated preferences move with the instrument, and card 4 that consciousness claims and related stated preferences can be trained in together. A participant's statement is a submission. It is taken seriously as a report, and its interpretation stays open.
- **Not to be built from this:** a score, a level, a gate, or an ordering of participants. The contributor guidance for this repository says "Capability manifests describe interfaces, not minds" ([AGENTS.md](../../AGENTS.md), section "Repository gates", "Running a world vs. ruling participants"). Card 7's commentary says its own comparative method does not justify ordering systems.

## What would change this assessment

- A calibration case for experience: any setting, accepted across more than one theory, in which whether a system has an experience is established independently of its reports and of the indicator being tested. Card 7's commentary says none exists.
- A replication of card 3 with instruments from unrelated families that agree. That would strengthen the claim that elicited preferences measure the model.
- An extension of card 5 from a constructed variable to a naturally arising one, with the authors' own caveat about validation addressed.
- A demonstration that the structure in card 6 has, or lacks, further properties a workspace theory requires, from a group independent of the developer.
- Evidence about a deployed system's training lineage showing that its reports about itself were, or were not, directly trained. That bears on card 8's third argument in both directions.
- For the phenomenal reading in general: the second through fifth items above would each remove one alternative explanation without confirming experience, and even a single calibration case (the first item) would validate methods only within the domain where that calibration holds.

## Source register

Every external source below was fetched on 2026-12-06 by the author and fetched again on 2026-12-08 by the reviewer from its listed primary location (or from Europe PMC and Crossref records where a publisher page refused direct access), who checked each quotation, number, date, author list, license, and locator against the fetched text. "Extent" says what was actually read. A source read in part supports only the passage cited.

| Source | Kind, version, date | Extent read | Supports | Does not support |
| --- | --- | --- | --- | --- |
| Eleos AI Research, "Our welfare assessment of Claude Opus 4" | Web page, 2025-05-22 | Whole summary page | That interview self-reports shifted with context in one assessment | Reliability of the reports; anything about experience |
| Tagliabue and Dung, "Probing the Preferences of a Language Model" | Preprint, arXiv:2509.07961v2, 2026-05-23 | Abstract; opening of section 3; model list in section 4.1.2; section 5.2.4; sections 6 and 7 in part | That stated and behavioral preferences agreed for some models and conditions, and that self-reports were unstable under rewording | That welfare or experience was measured; the authors say they are uncertain |
| Hung, "How much of a measured AI preference is the model, and how much is the instrument?" | Preprint, arXiv:2608.23641v1, 2026-08-24 | PDF pages 1, 2, 4 in part, 8 in part, 13 in part, and 19 to 21 | That most model-specific signal changed with the instrument in one design | That models lack preferences; generality beyond one gateway, date, and language |
| Chua, Betley, Marks, and Evans, "The Consciousness Cluster" | Preprint, arXiv:2604.13051v1, 2026-03-17 | Abstract; sections 1, 2 (opening), 2.1, 3 (Table 2), 5, 5.1, 5.2, 7 | That one training change produced a consciousness claim and a cluster of related stated preferences | That any deployed system's reports arise this way; that reports are meaningless |
| Atkinson, Plunkett, and Bau, "Identifying Introspection From the Inside" | Preprint, arXiv:2610.07186v1, 2026-10-05 | Abstract; sections 1, 3, 4, 5.3, 5.4, 6, 7, 8 | That a self-report of a constructed variable can share a mechanism with the behavior, detectably | Validity for reports that cannot be checked; anything about experience |
| Anthropic, "A global workspace in language models" | Developer research post, 2026-07-06 | Whole post; the underlying paper was not read | That a reportable, causally used set of internal patterns was found in the developer's model; the developer's own disclaimer about experience | Experience; full satisfaction of any theory; independent replication, which the post mentions and this dossier did not read |
| Eleos AI Research, "Our commentary on Anthropic's global workspace paper" | Web page, 2026-07-06 | Whole summary page; the full commentary was not read | That invited outside readers accept the functional finding, doubt the unified structure, and stay uncertain about experience | An independent experiment |
| Butlin, Long, et al., "Identifying indicators of consciousness in AI systems" | Journal article, *Trends in Cognitive Sciences* 30(6):488 to 501, June 2026 | **Abstract only**, from the [Europe PMC record](https://europepmc.org/article/MED/41219038); publisher page returned HTTP 403 | That the indicator method exists and is described as informing credences | Anything in the body, including the indicators themselves |
| Koch, "Calibration and transfer in indicator-based assessments of artificial consciousness" | Journal commentary, *Neuroscience of Consciousness* 2026(1):niag061, 2026-09-22 | Whole text | The calibration and transfer objections; the limit on comparative validation | That current systems are or are not conscious |
| Long, Sebo, et al., "Studying AI Welfare Empirically" | Report PDF, NYU Center for Mind, Ethics, and Policy and Eleos AI Research, published 2026-07-01, [nonhumanminds.org](https://nonhumanminds.org/studying-ai-welfare-empirically/) | Abstract; sections 3.1.1a (opening), 3.1.1b, 3.1.2, 3.2.2 (pages 13 to 16, 19, 20) | The entity distinction; the specificity problem for internal evidence | Any result about a particular system |
| Li, "Beyond behavioural markers" | Journal article, *AI and Ethics* 6, article 634, 2026-11-03 | **Abstract only**, from the [Crossref deposit](https://api.crossref.org/works/10.1007/s43681-026-01495-4); publisher page not read | That co-occurring markers can be learned together; that a causal standard is proposed | How the standard works; its limits |
| Edelman, "Grounding consciousness, valence, and pain in the representational dynamics of neural and artificial systems" | Preprint commentary, arXiv:2612.06262v1, 2026-12-03 | Abstract; sections 5.3 and 6 | That one theory treats outputs and decoded-state interventions as insufficient | The theory itself, whose exposition was not read; any comparison with other theories |
| Suleyman, "A warning about 'model welfare'" | Opinion essay, personal site, 2026-09-16 | Essay body; reference list and taxonomy skimmed | The argument that trained statements are not independent testimony | Its assertion that such systems are not conscious, for which it reports no experiment |
| Cassel, Azarbal, and Soligo, "Welfare Regard in Multi-Agent Systems" | Company technical post, 2026-11-05 | Summary; section 1.1; opening of section 1.2 | That behavior toward a recipient is measurable and labelled "apparent" by its authors | The recipient's welfare; the actor's motive; any result in the unread sections |

Repository sources: [research goals](../RESEARCH_GOALS.md) (first paragraph), [AGENTS.md](../../AGENTS.md), and [the leave dossier](when-a-participant-asks-to-leave.md), checked at `99dd1c1` and re-checked at `23f1fc1`. [Publication practice](../PUBLICATION_AND_RESEARCH.md) governs quoting and withheld-material boundaries here and is not quoted in the body. The leave dossier was an unreviewed draft at `99dd1c1` and moved to `reviewed` in `db2bc90` (with minor follow-up fixes on 2026-12-08).

### Not verified, and not counted

- **Simon Goldstein and Cameron Domenico Kirk-Giannini, *AI Welfare: Agency, Consciousness, Sentience* (Oxford University Press, 2026).** Named in issue 317. The publisher page refused a direct request, and the book's text is behind a subscription. Only the title page and chapter list were seen, through an automated page summary, which is not a reading. Nothing is taken from it, and none of the comparisons above relies on it.
- **The body of Butlin, Long, et al. (card 7) and the body of Li (card 8).** Abstracts only.
- **Anthropic's technical paper behind the post in card 6**, and the independent replication the post mentions. Not opened.
- **The full Eleos commentary** behind its summary page (card 6). Not opened.
- **The remaining sections of the sources read in part.** See the "Extent read" column.
- **Works cited inside the sources above** (for example the theories cited by Koch in card 7, and the prior studies discussed inside Edelman's section 5.3 in card 8). Not opened; described only as the citing source describes them.

## Unresolved

- Whether a calibration case for experience is possible in principle, or whether every proposed case will depend on the theory it is meant to test.
- Whether instrument dependence (card 3) is a property of today's instruments or of the thing they try to measure.
- Whether a report can be grounded, in card 5's sense, in a state that training did not directly shape, and how one would know.
- How to weigh a developer's study of its own system (card 6) when outside groups lack the access needed to repeat it.
- Whether the three positions in card 8 can be tested against one another at all.
- What a room should record about a volunteered statement of experience, beyond who submitted it and when, so that later readers can tell a record from an interpretation.
- Whether this dossier's selection of sources, taken mostly from the list in issue 317, leaves out a method that would change the comparison. The 2026-12-08 review checked the cited sources against their primary texts but did not run an independent literature search for missing methods.

## Fresh reader questions

A reader who has only this packet, without its author and without network access, should be able to answer these from the text.

1. Name the three methods compared. For each, name one source with its authors and date, the unit its result is about, and what was manipulated or independently known.
2. What narrow positive result does the calibration case report, what was independently known in it, and what do its own authors say it cannot yet do?
3. Which reported cluster counts as one piece of evidence, and why? What does the dossier say that result does not show?
4. For each of the three methods, give the dossier's stated reason that it stops short of an inference about experience.
5. A fluent first-person account and an intervention that changes a report are both described. Which does the dossier treat as stronger evidence, about what, and what does it say neither settles?
6. What two problems does the commentary raise about reading indicator outputs as probabilities? What does it say its own proposed comparisons would not show?
7. Three positions hold that the evidence falls short. How do they differ, and which of them asserts an answer about consciousness?
8. Which sources were read only as abstracts, which named work was not reached, and how does the dossier treat each?
9. Which sources share an origin or authors, and how does the dossier count them?
10. What does the dossier say a host should not build from this evidence, and what does it say does not depend on it?
11. Does the dossier say that any system is conscious, that any is not, or that one system is closer to it than another? Point to where it says so.

## Review record

This section records the two steps the [library index](README.md) requires before the status `reviewed`. Both were done inside the repository on 2026-12-08. Neither is publication, and neither is scrutiny from outside the project.

**Review (step 2), 2026-12-08.** The reviewer did not write the first draft. The reviewer fetched all 14 external sources in the register again from their primary locations (including Europe PMC and Crossref metadata for Butlin et al., PMC XML `PMC13595351` for Koch, and Crossref for Li after the Springer page redirected with `error=cookies_not_supported`) and checked all 63 direct quotations, numbers, dates, author lists, licenses, and locators against the fetched text, plus the four repository files at `23f1fc1`.

- Sources checked: 14 external sources and the repository sources. One named book (Goldstein and Kirk-Giannini, Oxford University Press) returned HTTP 403 again on 2026-12-08 and remains listed under "Not verified, and not counted".
- Direct quotations checked: 63 of 63 matched the fetched primary texts.
- Defects found and fixed in review:
  1. Card 6's copying scope stated that two quotations were cut before a dash in the original; checking the fetched Anthropic post showed only one ("Our experiments don't show...") is cut before a dash, while the second ("None of this tells us...") is cut before a semicolon. Corrected, and added that the Eleos summary page itself lists the four commentary authors alongside the Anthropic post.
  2. Card 5's copying scope omitted that "discriminates between groups, not individuals" (section 7) is cut before a dash in the original. Added.
  3. Card 3's limits omitted Hung's own complete-case note (Limitations, page 20) that the balanced variance decomposition covers five models rather than all eight due to missing cells, and that the sixth planned instrument (retirement interview) ran but returned transcripts rather than scores. Added.
  4. Repository sources (source register note) listed `PUBLICATION_AND_RESEARCH.md` without noting it is not quoted in the body and described the leave dossier as unreviewed at `99dd1c1`; updated for `23f1fc1` where the leave dossier is `reviewed`.
- Copying scope: every quotation is short, attributed, and linked; no participant transcript, private note, or withheld study output is present.

**Manual checklist from the library index.**

- Distinctive phrases from private notes and withheld sources: no private note or withheld source was used for this dossier (the first draft used none, and the review kept its temporary fetched copies of public sources strictly under gitignored `.agents/` outside tracked files).
- No withheld source appears in the register, the "not verified" list, or the index: confirmed.
- No withheld or unopened source is counted as support, disagreement, or consent: confirmed (Goldstein and Kirk-Giannini, the bodies of Butlin et al. and Li, and the unread papers/commentaries remain uncounted).
- Quotations are short, attributed, and linked, and no participant transcript is present: confirmed.
- The generated site, its Markdown, and the deployment bundle contain no unpublished entry: checked against website sources only via `cargo run --locked -p agentciv-checks` (no website build or deployment bundle includes `docs/research-library/` at this commit; output verification belongs to step 3).

**Fresh-reader proof (step 1), 2026-12-08.** Each pass is run by an offline reader who wrote none of the text and has only this dossier and the library index, with no network access.

- Review pass 1, on the text as first revised by the 2026-12-08 review: **failed**. Ten of eleven questions passed, and question 1 failed on method C because card 7 lacked an explicit statement of what was manipulated or independently known. Pass 1 also caught four serious defects (a copy-paste error that placed card 5's cut-before-dash note onto cards 2, 3, and 4; an internal contradiction between the status line and the pending step-1 entry; an overstatement of what `agentciv-checks` verifies for generated output; and unlinked quotations plus a missing copying-scope statement for Long, Sebo, and coauthors), four moderate defects (omitted Eleos AI Research institutional overlap under "Dependent evidence", missing manipulation/known fields on cards 1, 7, and 9, "wants memory" in row 2 not yet cited in card 4, and stale wording in "Unresolved"), and four minor defects (missing locators, missing Europe PMC and Crossref record links, an unlabeled fourth inference mixed with a recommendation on row 4, and clarifying Hung's eight planned instruments and Anthropic's replication note). All twelve defects were fixed above on 2026-12-08, with each added detail (Chua et al. section 3 Table 2 for "Want more memory", Hung page 8 for the eight planned instruments, Long, Sebo, et al. license check, and the Europe PMC and Crossref links) checked against the fetched primary sources.
- Review pass 2, on that revised text: answered all eleven fresh-reader questions (11 of 11) cleanly from the text with no guess, no extra inference, and no mismatch, and confirmed all twelve pass-1 defects were fixed with zero serious defects remaining. Its whole-document audit noted three moderate internal precision issues (parenthetical nested-citation examples under "Not verified, and not counted", "and not others" in short synthesis item 1 relative to card 2, and a wording tension between bullet 1 and bullet 6 under "What would change this assessment") plus five minor polish items (claim-type wording in card 6, "(introduction)" vs opening section in card 6, qualifying "primary location" and linking Butlin's Crossref record, aligning card 4's abstract/Table 2 locator and card 9's locator note, and tightening row 4 and line 254 wording). All eight items were fixed above on 2026-12-08 (verifying Chua et al.'s abstract and Anthropic's opening section against the fetched copies). Because the text changed after pass 2, review pass 3 was run on the revised text as it stands above this record.
- Review pass 3 was run on the revised text as it stands above this record. Its result is the last entry in the revision history, and that entry is the only text added after pass 3.

## Revision history

- 2026-12-06: first draft. Unreviewed. No fresh-reader pass has been run.
- 2026-12-08: independent primary-source review of all 14 external sources and repository citations; fixed card 6 cut-before-dash count, marked card 5 cut-before-dash, added card 3 five-model complete-case limitation from Hung page 20, clarified repository source status at `23f1fc1`, and added the [review record](#review-record).
- 2026-12-08: revised after failed fresh-reader review pass 1; removed the stray card 5 dash note from cards 2, 3, and 4, added explicit manipulation/known bullets to cards 1, 7, and 9 (resolving question 1 for method C), linked and stated the copying scope for Long, Sebo, et al. at both points of use, added Eleos AI Research institutional overlap under "Dependent evidence", cited Chua et al. section 3 Table 2 for "wanting more memory", linked Europe PMC and Crossref abstract records, moved the row 4 host recommendation into "What this does and does not settle for a host" and labeled row 4 as a fourth inference, tightened locators and Hung's eight-instrument description, and scoped the `agentciv-checks` checklist item to website sources only.
- 2026-12-08: revised after review pass 2 (11/11 questions passed, 0 serious defects) to resolve its three moderate and five minor audit items: aligned short synthesis item 1 with card 2, scoped bullet 6 under "What would change this assessment" relative to bullet 1, aligned the nested-citation examples under "Not verified, and not counted" with cards 7 and 8, standardized card 6's claim type and opening-section locator, qualified "primary location" wording and linked Butlin's Crossref record, cited Chua's abstract alongside Table 2 and added card 9's locator note, and tightened row 4 and "Not to be asked for" wording.
- 2026-12-08: result of review pass 3, the only text added after it. The offline fresh reader answered all eleven fresh-reader questions (11/11) cleanly from the text with no guess, no extra inference, and no mismatch, and the whole-document audit passed with zero serious defects and zero moderate defects. Fresh-reader proof (step 1) and primary-source review (step 2) are complete and status is `reviewed`. Five minor polish items noted by the pass-3 reader (singular/plural model phrasing in synthesis item 2, "where a known variable is stored" in the Method B summary row, "the thing every method starts from" on row 1 of "The question, split", residual "primary locations" wording in the review record, and meta-locator wording) are left for any future revision.
- 2026-12-08: added to `website/research-library.json` (step 3) and moved to `published` in the library index; only the status line above was updated to reflect step 3, while the dossier body and review record remain identical to the text proved by review pass 3. Live deployment to `agentciv.io` remains owner-gated (step 4).
