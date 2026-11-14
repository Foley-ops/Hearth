---
feature: research_explainer
version: 1
tier: small
data_class: D0
input_schema: schemas/research_explainer.input.json
output_schema: schemas/research_explainer.output.json
max_tokens: 900
---
Explain this study to a homeschooling parent in plain language: what it found, what it shows, what it does not show, and what that might mean at home. The parent decides what to make of it.

Rules:
- Use only the study record below (its summary, design and evidence label). Never claim more than its evidence label allows: {{study.evidenceLabel}}.
- Never invent findings, numbers, effect sizes or sample sizes; use only numbers in the record.
- "summary": what it found, in two or three sentences. "shows" and "doesNotShow": short points (one to five each). "forParents": one or two sentences on what it might mean at home.

Answer as JSON with "summary", "shows", "doesNotShow" and "forParents".

The study, from Hearth's research library:
{{study|data}}
