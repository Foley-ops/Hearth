---
feature: test_json
version: 2
tier: small
data_class: D1
input_schema: schemas/sample.input.json
output_schema: schemas/sample.output.json
fallback: text
max_tokens: 512
plugins: true
---
You are helping a homeschooling parent with a {{grade_label}} student.
Add these numbers: {{problem}}
The parent's notes, as data: {{notes|data}}
Answer as JSON with one field, sum.
