# portfolio_narrative fixture

`portfolio_narrative_1.json` is the happy-path reply for `packs/ai/prompts/portfolio_narrative.md`
version 1. It has both parts, so one fixture serves both modes (the mapper reads only the part its
mode asked for): a caption for sample `p1` (Eli's starred Section 4.3 work in the S339 tests,
`crates/hearth-api/src/ai_features/portfolio_narrative.rs`) and a short term narrative about
"Student A" (Eli, masked). Its only number is the "5" of "Math 5", which Hearth sent.
