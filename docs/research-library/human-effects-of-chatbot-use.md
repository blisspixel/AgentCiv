# What can human relationships with conversational systems tell us?

**Status:** `published` in the site build. Written 2026-12-25. Kind: dossier. This reading comparison for [issue 691](https://github.com/blisspixel/AgentCiv/issues/691) reports no new participant study. Live deployment follows the separate [publication gate](README.md#before-a-dossier-can-be-published).

**Edition:** `dossier:human-effects-of-chatbot-use`, revised 2026-12-29. Research fields include human-computer interaction, social psychology and ethics. Topics include attribution, advice-taking, well-being and study design. The [original draft](https://github.com/blisspixel/AgentCiv/blob/8bb19bf83f60485e9cd9b3845c996f3464c4e0e1/docs/research-library/human-effects-of-chatbot-use.md) and the revised reading remain one dossier.

## The question

Can a person treat a digital interlocutor with consideration, retain independent judgment, and freely choose either social interaction or a practical task? What would count as benefit or harm to the human participant, and what cannot be inferred about the other participant? Distinguish five things that are often treated as one: perceived competence, attributed experience, interpersonal warmth, confidence in an answer, and the person's ability to make and reverse a choice. A claim about any one does not settle the others.

**Short summary.** A survey respondent can allow that a chatbot might have experiences and still reject its advice. A user who spends more time chatting may have been lonelier to begin with. Neither observation tells us how to treat another person or what a digital system experiences.

## Abstract

This comparison follows one four-week trial through three preprint editions, contrasts its outcomes with a survey of human attributions, and checks a claim about trust against a separate advice task. In the trial, the distinction between a small effect and an uncertain estimate depends on the outcome and the stated margin. In the survey, the share above a scale minimum depends on what readers take the question to mean. The advice task tests a behavioral response to a claimed source. The studies leave open whether habits acquired in conversation with a system carry over into conduct toward people.

## Two observations, different units

| Source | What the study actually addresses | Limit |
| --- | --- | --- |
| [Fang et al., revised preprint v3](https://arxiv.org/html/2503.17473v3), sections 2-3, supplementary section 11, Fig. 4 and Table S32 | Four weeks, nine assigned combinations of voice or text and conversation topic, 981 participants in the analysis. The evidence for equivalence varied by outcome. Greater self-selected use was associated with slightly worse reported outcomes. | All groups used the chatbot. The trial compares assigned conditions within a particular interface and population. It cannot establish the effect of using any chatbot versus none, or the causal effect of time spent. |
| [Colombatto and Fleming (2024)](https://doi.org/10.1093/nc/niae013), Methods, Results, Fig. 1, Discussion | July 2023 survey of 300 US adults recruited through age/gender stratification online. 67% gave a rating above the scale's minimum for ChatGPT's capacity to experience. Another 33% gave the minimum. The authors report a frequency-of-use association. | The scale could capture perceived degree or credence; the initial explanation may prime responses. It is a cross-sectional human judgment measure, not a measure of ChatGPT's inner experience or a causal effect of use. |

Do not pool 981 and 300, or interpret higher perceived experience as greater accuracy or dependency. One study investigates human well-being under assigned conditions and observed behavior. The other investigates human attributions. Both leave room for human differences and alternative explanations.

## Why exact editions matter

| Preprint | What the abstract emphasizes |
| --- | --- |
| [v1, March 21, 2025](https://arxiv.org/abs/2503.17473v1) | Apparent advantages for voice under some usage conditions and differences by topic. |
| [v2, October 2, 2025](https://arxiv.org/abs/2503.17473v2) | No significant experimental-condition effects. Heavier voluntary use remained associated with poorer outcomes. |
| [v3, December 23, 2026](https://arxiv.org/abs/2503.17473v3) | The same absence of significant assigned-condition differences, with additional evidence of equivalence for loneliness and socialization. |

For [the research graph](https://github.com/blisspixel/AgentCiv/issues/694), count one trial with three editions. Keep the exact edition attached to each claim. The abstracts show when the emphasis changed. They cannot establish which analysis changed first or why. The v3 authors report journal acceptance. The final publisher edition was not checked.

### Who completed the trial?

The [v3 main text](https://arxiv.org/html/2503.17473v3) and [supplementary section 11](https://arxiv.org/html/2503.17473v3#S11a) use different descriptions of completion. The main text calls 981 participants completers in one place and describes exclusions elsewhere. The supplementary participant flow distinguishes 2,539 randomized, 1,911 who completed the initial survey, 1,394 who completed the four-week protocol and 981 analyzed. We use the last figure for the analyzed sample. That is 38.6% of those randomized and 70.4% of those completing the protocol. Those fractions describe sample selection. They cannot tell us how missing outcomes would have changed the estimates.

### When is a small estimate informative?

[Supplementary Table S32](https://arxiv.org/html/2503.17473v3#S12.T32) compares each pair of modes and each pair of topics. A contrast meets the authors' equivalence criterion when its 90% confidence interval lies entirely within ±0.20 residual standard deviations. The equivalence tests themselves had no adjustment for multiple comparisons. Keep them separate from the multiplicity-adjusted tests for differences.

For engaging voice versus text, the loneliness interval ran from -0.161 to +0.095. Both endpoints lie inside the margin. The emotional dependence interval ran from -0.218 to +0.048. Its lower endpoint lies outside the margin, leaving equivalence unresolved. Across all six contrasts per outcome, all six met the criterion for loneliness and all six for socialization. Three emotional dependence contrasts and two problematic use contrasts remained inconclusive. This comparison depends on the chosen margin. It does not establish safety for any individual.

## Does attributing experience predict following advice?

On the 2024 survey's 1-to-100 scale, both 2 and 100 count above the minimum. The reported 67% is a share of respondents, not a probability that ChatGPT has experiences. Nor did that survey ask people to stake a decision on an answer.

A separate [2025 experiment by Colombatto, Birch and Fleming](https://doi.org/10.1038/s44271-025-00262-1) reported 410 participants. They could revise a factual choice after seeing advice presented as coming from ChatGPT. The researchers constructed the recommendations from previous participants' choices to control their accuracy. The authors found evidence against a positive correlation between consciousness ratings and following advice in this task (Fig. 1C). This result challenges a simple prediction that greater attribution always means greater deference. It says little about emotionally charged choices or actual model accuracy. The attribution itself was measured, so a causal effect of belief remains unresolved.

The broader [R29 working paper](../open-questions/r29-what-it-does-to-us.md) discusses these studies alongside social behavior and possible carry-over to human relationships. Counting that synthesis alongside this one adds no independent observations.

## Two credible interpretations (proposals, not findings)

- **Protect human judgment.** A considerate tone can make an incorrect answer easier to trust. A participant might value practical help and not want any invitation to socialize. Design for truthfulness, disclosed uncertainty, private exit, access to alternative information and support, no pressure to return or to agree about consciousness.
- **Protect the possibility of meaningful relationships.** A participant might value a voluntary conversation on its own terms, not only for productivity. An uncertain account of experience does not require treating every social choice as deception. Preserve opportunities to participate or decline without assuming a shared relationship, romantic attachment, or entitlement to attention.

Neither framing alone is a proof of human flourishing or digital experience. A user might leave more informed after a warm but accurate conversation, or decline a polite invitation with no negative consequences. A technically correct answer can still leave a person unable to verify important facts. Treat these as possible counterexamples, not observed outcomes.

## Cross-disciplinary research next

- [Comparative anthropology, issue 706](https://github.com/blisspixel/AgentCiv/issues/706): what range of social meanings is missed by measuring a particular US English-speaking population? Henrich, Heine and Norenzayan's [2010 review](https://doi.org/10.1017/S0140525X0999152X) cautions that results from unusually narrow populations do not warrant human-wide conclusions. It cannot characterize digital populations or individual beliefs.
- [Methods, issue 612](https://github.com/blisspixel/AgentCiv/issues/612): document the proposed comparison and meaningful effect criterion before results. The [Center for Open Science's Registered Reports approach](https://www.cos.io/initiatives/registered-reports) separates design review from actual outcomes, and its [consciousness initiative](https://www.cos.io/consciousness) offers a domain-relevant example. A repository plan is not journal peer review.
- [Agency and evidence](what-warrants-an-inference-about-digital-experience.md): a judgment of how the interface feels to one human is distinct from determining whether another participant has experience.

If there is interest in a future study, start with a literature comparison and invented accessibility cases, not participant observation: compare a transparently courteous UI against an equally accurate transparently task-oriented UI, including someone who declines all social features. Match functionality, rights, control, time, cognitive load, and ease of departure. No hidden tracking, performed suffering, participant manipulation, recruitment or experiment is authorized here. A future human study needs independent ethical review and meaningful consent. Keep exploratory observations distinct from preregistered results and preserve null or negative results.

## Source register

The original checks date to December 25, 2026. The December 29 revision distinguishes later checks below.

| Source and edition | Read depth and locator | Copying and limits |
| --- | --- | --- |
| Fang et al., arXiv:2503.17473v1 | Author abstract and submission history only, pinned v1 URL above. | Link and paraphrase, no article text or data reproduced. Original analysis not fully re-read. |
| [Fang et al., arXiv:2503.17473v2](https://arxiv.org/abs/2503.17473v2) | Abstract and submission history only, December 29. | Link and paraphrase. No full-text comparison of v1 and v2. |
| Fang et al., arXiv:2503.17473v3 | Selected author text: abstract, Methods (Participants, equivalence tests), Results (modality/topic, daily duration), Discussion Limitations, Fig. 4/Table S32, funding and competing interests. December 29 check includes supplementary section 11 and Table S32. | Page declares CC BY-NC-ND 4.0. Link and report limited facts in original words, not redistribute or adapt article or conversations. OpenAI funded the work and four authors are employees. The authors declare no competing interests. No reanalysis of participant-level data. |
| Colombatto and Fleming, DOI 10.1093/nc/niae013, published April 13, 2024 | Selected sections: abstract, Methods (Participants and Procedure), Results Fig. 1, Discussion. | Publisher declares CC BY-NC 4.0. Linked, paraphrased, no data or stimulus material retained. |
| Henrich, Heine and Norenzayan, DOI 10.1017/S0140525X0999152X | Publisher abstract and bibliographic record, June 2010. | No full paper reviewed, no article text copied. |
| Center for Open Science, Registered Reports and consciousness initiative | Official pages, description of review stages and the historical initiative. | Linked and summarized; method example only, not a new funded study. |
| [Colombatto, Birch and Fleming 2025, PMC12104094.2](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC12104094/fullTextXML) | December 25 retrieval failed. On December 29 the deposited article was accessible. Selected text checked in the abstract, Methods (Advice-taking task) and Results (Consciousness attributions, Fig. 1C). | Article declares CC BY 4.0. Link and paraphrase only. No stimuli or respondent data copied. |
| Moral Concern for AI (OSF 38a6j) | Listed in issue 691. Retrieval failed during the original check. | Unverified in this dossier. No inference drawn from its absence. |

## Fresh reader questions

1. Why do the three Fang editions count as one study? Which abstract already reported no significant experimental-condition effects in 2025?
2. Why is a non-significant result not sufficient to establish equivalence for every outcome?
3. Can the association between time spent and well-being establish direction of causation?
4. What did the survey measure, and what does it not measure about digital participants?
5. Can a person decline a social interface in both proposed designs? What is still not an authorized study?
6. How many people completed the four-week protocol, and how many were included in the analysis?
7. Who supplied the underlying recommendations in the 2025 advice task? What does that limit?

## Review record

**2026-12-31.** An offline reader who did not write the dossier answered all seven questions from the [December 29 packet](https://github.com/blisspixel/AgentCiv/blob/f0bcf6e5ee3bb301f50a23477998c562198b59e4/docs/research-library/human-effects-of-chatbot-use.md) alone. The reader supplied a passage for each answer and distinguished design requirements from implemented controls. This checks one reading of the packet. It measures no population response.

A separate reviewer checked the three preprint abstracts and dates, the selected version 3 passages including supplementary section 11 and Table S32, the survey, the advice task, the generalization caution and the methods links against the source record. The reviewer found no quotation or copied figure, transcript, stimulus or respondent record requiring reproduction permission for this text. Source links and summaries carry no permission to republish the underlying works. No journal edition, raw participant records or independent replication were checked. The unverified lead remains outside the evidence. The reading and the seven questions are unchanged.

**December 29, 2026 revision.** The [December 25 draft](https://github.com/blisspixel/AgentCiv/blob/8bb19bf83f60485e9cd9b3845c996f3464c4e0e1/docs/research-library/human-effects-of-chatbot-use.md) omitted the middle edition and used 981 for completion. This revision follows the [edition and equivalence review note](https://github.com/blisspixel/AgentCiv/pull/725#issuecomment-8069661737), distinguishes the participant-flow denominators, and adds the advice countercase. The revising contributor checked selected primary passages. Independent reading and source and copying review of the revised text are still required. Keep this dossier unlisted.

**December 31, 2026 publication.** The independent reading and source and copying checks recorded above supersede the December 29 hold. The website allowlist now includes the reviewed comparison. The source section uses the shared heading "Source register" so readers can open it directly from the library. The analysis and questions are unchanged.
