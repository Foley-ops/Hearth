# ask_hearth fixture

`ask_hearth_1.json` is the happy-path **final** reply for `packs/ai/prompts/ask_hearth.md`
version 1. A fixture file holds one reply, so the tool turns before it are scripted in the S340
tests (`crates/hearth-api/src/ai_features/ask_hearth.rs`) with `MockProvider::on("ask_hearth@1",
[ToolCall…, ToolCall…, <this reply>])`.

It fits the household those tests set up: Eli (masked as "Student A") has one Math 5 assignment
under way, "Section 4.3". The tool call `hearth_list_assignments {studentId: "s1", status: "in_progress"}`
hands out `a1` for it; `c1` is Math 5 from the prompt. The only numbers ("5", "4.3") are in the
prompt or the tool result, so the draft has no "Check numbers" warning.
