//! What an engine's command line can carry (ADR-175). Both engines are run with an argument array,
//! never a shell line, but on Windows `whisper-cli` and `sherpa-onnx-offline-tts` read their
//! arguments in the ANSI code page (a plain `main`, not `wmain`). A character outside that code page
//! reaches them as `?`, and even one inside it (`é` in code page 1252) is not UTF-8 any more. Found
//! by running the real engines (whisper.cpp v1.9.5, sherpa-onnx v2.0.1) on Windows:
//!
//! - a path under a folder named `张` was "not found" by whisper-cli;
//! - "Café naïve" was read as two skipped words (0.2 s of audio), and "你好" as "??".
//!
//! So each engine runs in the job's temp folder, and a path with a non-ASCII character is given
//! relative to it when that relative path is plain ASCII ([`engine_path`]). Text is folded to the
//! letters an English voice reads ([`fold`]), and on Windows anything left that isn't ASCII becomes
//! a space ([`argv_text`]).

use std::path::{Component, Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

/// `to` relative to the folder `from`: both absolute, with the same drive and root, and `from`
/// without `.` or `..`. `None` otherwise.
pub fn relative(to: &Path, from: &Path) -> Option<PathBuf> {
    if !to.is_absolute() || !from.is_absolute() {
        return None;
    }
    let t: Vec<Component> = to.components().collect();
    let f: Vec<Component> = from.components().collect();
    let common = t.iter().zip(&f).take_while(|(a, b)| a == b).count();
    // The drive and the root must be shared, and only plain folder names are walked back up.
    let shared_root = f.iter().take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).count();
    if common < shared_root.max(1) || f[common..].iter().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let mut r = PathBuf::new();
    for _ in common..f.len() {
        r.push("..");
    }
    for c in &t[common..] {
        r.push(c.as_os_str());
    }
    (!r.as_os_str().is_empty()).then_some(r)
}

/// The path to put on an engine's command line when the engine runs in `cwd`. On Windows a path
/// with a non-ASCII character becomes relative to `cwd` if that is plain ASCII
/// (`<data_dir>/speech/models/…` from `<data_dir>/speech/tmp` is `..\models\…`); everywhere else,
/// and for an ASCII path, it is unchanged.
pub fn engine_path(p: &Path, cwd: &Path) -> PathBuf {
    if !cfg!(windows) || p.to_str().is_some_and(|s| s.is_ascii()) {
        return p.to_path_buf();
    }
    relative(p, cwd).filter(|r| r.to_str().is_some_and(|s| s.is_ascii())).unwrap_or_else(|| p.to_path_buf())
}

/// One character as ASCII, if it has a plain form: typographic punctuation, a few letters with no
/// decomposition (`æ`, `ß`, `ø`, `ł` …), else the letters of its compatibility decomposition without
/// accents (`é` → `e`, `ﬁ` → `fi`, a no-break space → a space).
fn ascii_of(c: char) -> Option<String> {
    let s = match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => "'",
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '«' | '»' => "\"",
        '\u{2010}'..='\u{2015}' | '\u{2212}' => "-",
        '…' => "...",
        'æ' => "ae",
        'Æ' => "AE",
        'œ' => "oe",
        'Œ' => "OE",
        'ß' => "ss",
        'ø' => "o",
        'Ø' => "O",
        'đ' | 'ð' => "d",
        'Đ' | 'Ð' => "D",
        'ł' => "l",
        'Ł' => "L",
        'ı' => "i",
        'þ' => "th",
        'Þ' => "Th",
        _ => {
            let base: String = c.nfkd().filter(|m| !unicode_normalization::char::is_combining_mark(*m)).collect();
            return (!base.is_empty() && base.is_ascii()).then_some(base);
        }
    };
    Some(s.to_string())
}

/// Text with every character that has a plain ASCII form folded to it ("Café naïve — Zoë" →
/// "Cafe naive - Zoe"); anything else (`你好`) stays. sherpa-onnx 2's English lexicon has no
/// accented words, so an accented word would be skipped rather than read.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match (c.is_ascii(), ascii_of(c)) {
            (true, _) => out.push(c),
            (false, Some(a)) => out.push_str(&a),
            (false, None) => out.push(c),
        }
    }
    out
}

/// Text for an engine's command line: on Windows [`fold`]ed, with anything still not ASCII turned
/// into a space and the whitespace collapsed; elsewhere (UTF-8 arguments) unchanged.
pub fn argv_text(text: &str) -> String {
    if !cfg!(windows) {
        return text.to_string();
    }
    let ascii: String = fold(text).chars().map(|c| if c.is_ascii() { c } else { ' ' }).collect();
    ascii.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{argv_text, engine_path, relative};
    use crate::ai::speech::stt::{SttOptions, WhisperCli};

    #[test]
    fn relative_paths_between_absolute_folders() {
        let root = std::env::temp_dir().join("hearth-argv");
        let (tmp, models) = (root.join("speech").join("tmp"), root.join("speech").join("models"));
        assert_eq!(relative(&models.join("m.bin"), &tmp), Some(Path::new("..").join("models").join("m.bin")));
        assert_eq!(relative(&tmp.join("a.wav"), &tmp), Some(PathBuf::from("a.wav")));
        assert_eq!(relative(&root, &tmp), Some(Path::new("..").join("..")));
        assert_eq!(relative(&tmp, &tmp), None, "the folder itself");
        assert_eq!(relative(Path::new("m.bin"), &tmp), None, "not absolute");
        assert_eq!(relative(&models, Path::new("tmp")), None, "not absolute");
        assert_eq!(relative(&models, &tmp.join("..").join("x")), None, "a .. to walk back");
        if cfg!(windows) {
            assert_eq!(relative(Path::new(r"D:\models\m.bin"), Path::new(r"C:\data\tmp")), None, "another drive");
        }
    }

    #[test]
    fn engine_paths_survive_the_windows_command_line() {
        let root = std::env::temp_dir().join("hearth-argv").join("Zoë 张").join("speech");
        let tmp = root.join("tmp");
        let model = root.join("models").join("ggml-base.en.bin");
        let ascii = std::env::temp_dir().join("hearth-argv").join("plain");
        assert_eq!(engine_path(&ascii, &tmp), ascii, "an ASCII path is never changed");
        if cfg!(windows) {
            assert_eq!(engine_path(&model, &tmp), Path::new("..").join("models").join("ggml-base.en.bin"));
            assert_eq!(engine_path(&tmp.join("job.wav"), &tmp), PathBuf::from("job.wav"));
            // No ASCII way there: the path is passed as it is.
            let other = std::env::temp_dir().join("hearth-argv").join("Ελένη").join("m.bin");
            assert_eq!(engine_path(&other, &tmp), other);
        } else {
            assert_eq!(engine_path(&model, &tmp), model, "UTF-8 arguments carry any path");
        }
    }

    #[test]
    fn whisper_prompt_on_the_windows_command_line() {
        let cli = WhisperCli {
            bin: "/opt/whisper-cli".into(),
            model: "/models/ggml-base.en.bin".into(),
            threads: 4,
            tmp: "/data/speech/tmp".into(),
        };
        let o = SttOptions {
            vocabulary: vec!["Zoë".into(), "张伟".into(), "Life of Fred".into()],
            ..SttOptions::default()
        };
        let a = cli.args(Path::new("a.wav"), Path::new("a"), &o);
        let prompt = a.last().unwrap().to_string_lossy().to_string();
        if cfg!(windows) {
            assert_eq!(prompt, "Zoe, Life of Fred", "a word with nothing ASCII left is dropped");
        } else {
            assert_eq!(prompt, "Zoë, 张伟, Life of Fred");
        }
        assert_eq!(argv_text("  a\u{2014}b  "), if cfg!(windows) { "a-b" } else { "  a\u{2014}b  " });
    }
}
