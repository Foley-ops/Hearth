# word_help fixtures

`word_help_1.json` answers any word with the meaning of "fraction". The tests queue their edge
replies inline (`MockProvider::on("word_help@1", …)`): an answer that gives away an open answer key
(`It is 3/4.`), a placeholder name, a link, a reply too long, an empty meaning (a word not to explain).

The tests set the keys `4.3.1 = 3/4` and `4.3.2 = 47` on Eli's "Sample Math 5" and tie Eli's
"Section 4.3" to its first section, so those keys are open for him.
