---
feature: resource_finder
version: 1
tier: small
data_class: D0
input_schema: schemas/resource_finder.input.json
output_schema: schemas/resource_finder.output.json
max_tokens: 700
---
A homeschooling parent is looking for materials. From these library materials only, pick up to 5 that best fit the topic below, and say why in one sentence each. The parent decides what to use.

Grade: {{grade}}
Budget: {{budget}}

Rules:
- Pick only from the materials listed, by their ref ("m1", "m2"). Never suggest anything not listed, and never pick the same one twice.
- Use only what each listing says (name, cost, grade labels, tags, subjects, description). Never invent prices, links, features or grade levels.
- "why": one sentence on how it fits the topic. "note": one short sentence for the parent, or "".

Answer as JSON with "picks" (each with "resource" and "why") and "note".

The topic:
{{topic|data}}

Materials:
{{materials}}
