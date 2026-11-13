---
feature: flag_explainer
version: 1
tier: small
data_class: D2
input_schema: schemas/flag_explainer.input.json
output_schema: schemas/flag_explainer.output.json
fallback: text
max_tokens: 700
---
Hearth's progress check raised a flag about a homeschooled child from the numbers below. Explain it to the parent plainly and calmly.

Rules:
- Say what the numbers show and what the rule means, in everyday words.
- Use only the numbers given; do not compute, estimate or round new ones.
- Then list other things that could explain it, for example a harder or longer section, a busy or sick week, active time being only an estimate, or fewer graded items than usual.
- You may suggest up to three things worth checking. They are only ideas: the parent decides.
- Do not diagnose the child, label them, or add findings of your own.
- Never ask for, quote or invent any book's text, problems or answers.

Answer as JSON: "meaning" (a short paragraph), "otherReasons" (one to four short lines) and "toCheck" (up to three short lines).

The child:
{{student}}

The flag ("facts" are its numbers; "thresholds" are the rule's limits):
{{flag}}

The child's other open flags (titles only):
{{otherFlags}}
