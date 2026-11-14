# Speech fixtures (S346, ADR-146)

Tests never run a real speech engine unless a developer points them at one
(`HEARTH_TEST_WHISPER_BIN` and `HEARTH_TEST_WHISPER_MODEL`; see docs/DEFERRED.md S346). These files let the
WAV reader, the whisper.cpp output parser and `FakeStt` be tested offline.

| File | What it is |
|---|---|
| `we-did-fractions.wav` | "We did thirty minutes of fractions and an hour nature walk with June." 16 kHz, mono, PCM16, about 4.4 s. Its `fmt ` chunk is 18 bytes (SAPI writes `cbSize`), which the reader must accept. |
| `narration-river.wav` | "The river was fast after the rain. We saw a heron on the bank. It flew away." 16 kHz, mono, PCM16, about 6.7 s. |
| `transcripts.json` | What each spoken file says. `FakeStt::from_fixtures` keys each text by the SHA-256 of that file's 16 kHz samples, so an unknown recording is a loud error. It contains "June" on purpose: it is what was **said**, and later steps prove the name is masked downstream. |
| `whisper-out.json` | A whisper.cpp `-oj` output written by hand to the documented format: two speech segments, one `[BLANK_AUDIO]` segment, `"result": {"language": "en"}`. |
| `contract-440hz.wav` | 0.25 s of a 440 Hz sine at amplitude 0.5, 16 kHz (4,000 samples). The cross-language contract: Rust `wav::read` and the browser encoder (`web/src/lib/speech/wav.ts`, S348) are tested against it. Sample rule: `trunc(clamp(x, -1, 1) * 32767)`. |
| `fake-ggml.bin` | The ggml magic (`lmgg`) followed by 60 bytes. A stand-in model for the download and import tests; it is not a model. |
| `make.ps1` | Regenerates the two spoken files. |
| `make-contract.mjs` | Regenerates `contract-440hz.wav` and `fake-ggml.bin` (`node fixtures/speech/make-contract.mjs`). |

The spoken fixtures were **synthesized on the build machine with Windows' built-in SAPI voice**
(PowerShell `System.Speech.Synthesis.SpeechSynthesizer`, `SetOutputToWaveFile` with
`SpeechAudioFormatInfo(16000, Sixteen, Mono)`). They hold no person's voice, no child's voice and no
copyrighted text, and making them needed no download. Regenerating them on another machine may give other
bytes (another voice), which changes their hashes; `FakeStt` computes the hashes when it loads, so the tests
still pass.
