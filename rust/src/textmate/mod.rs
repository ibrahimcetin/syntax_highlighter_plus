//! A TextMate grammar tokenization engine on top of Oniguruma.

mod grammar;
mod raw;
mod regex;
mod tokenizer;

use std::sync::{Mutex, OnceLock};

use anyhow::Result;

pub use tokenizer::ScopeSpan;

use grammar::Registry;

static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();

/// Language ids (grammar file stems) of every bundled grammar.
pub fn language_ids() -> Vec<String> {
    let mut ids = Registry::language_ids();
    ids.sort();
    ids
}

/// Tokenizes `source` with the grammar registered for `language`.
///
/// Returned offsets are absolute UTF-16 code-unit indices into `source`.
pub fn tokenize(language: &str, source: &str) -> Result<Vec<ScopeSpan>> {
    let registry = REGISTRY.get_or_init(|| Mutex::new(Registry::default()));
    // If an earlier call panicked, start over with a fresh registry (it may
    // hold a half-compiled grammar) instead of failing until app restart.
    // The old registry's leaked raw grammars stay leaked; panics are rare.
    let mut registry = registry.lock().unwrap_or_else(|poisoned| {
        registry.clear_poison();
        let mut guard = poisoned.into_inner();
        *guard = Registry::default();
        guard
    });
    let (scope, root) = registry.grammar_for_language(language)?;
    Ok(tokenizer::tokenize_source(&registry, root, &scope, source))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scopes_at(tokens: &[ScopeSpan], source: &str, needle: &str) -> Vec<String> {
        let pos = source.find(needle).expect("needle not in source") as u32;
        // Sources in these tests are ASCII, so byte == UTF-16 offsets.
        tokens
            .iter()
            .find(|t| t.start <= pos && pos < t.end)
            .map(|t| t.scopes.clone())
            .unwrap_or_default()
    }

    fn has_scope_prefix(scopes: &[String], prefix: &str) -> bool {
        scopes.iter().any(|s| s.starts_with(prefix))
    }

    #[test]
    fn python_basics() {
        let src = "def foo():\n    return 'hi'\n";
        let tokens = tokenize("python", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "def"), "storage.type.function"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "foo"), "entity.name.function"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "return"), "keyword.control"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "hi"), "string"));
    }

    #[test]
    fn dart_basics() {
        let src = "class Foo {\n  final String name = \"x\";\n}\n";
        let tokens = tokenize("dart", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "class"), "keyword"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "\"x\""), "string"));
    }

    #[test]
    fn json_nested() {
        let src = "{\"a\": [1, true, null]}";
        let tokens = tokenize("json", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "true"), "constant.language"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "1"), "constant.numeric"));
    }

    #[test]
    fn rust_multiline_string() {
        // begin/end rule spanning lines
        let src = "let s = \"line one\nline two\";\nlet x = 1;\n";
        let tokens = tokenize("rust", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "line one"), "string"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "line two"), "string"));
        assert!(!has_scope_prefix(&scopes_at(&tokens, src, "x = 1"), "string"));
    }

    #[test]
    fn markdown_embedded_grammar() {
        // Exercises cross-grammar includes and begin/while rules.
        let src = "# Title\n\n```python\nx = 'y'\n```\n\n> quoted\n";
        let tokens = tokenize("markdown", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "# Title"), "heading") ||
                has_scope_prefix(&scopes_at(&tokens, src, "Title"), "markup.heading") ||
                scopes_at(&tokens, src, "Title").iter().any(|s| s.contains("heading")));
        // The embedded python string should carry python string scopes.
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "'y'"), "string"));
    }

    #[test]
    fn utf16_offsets() {
        // '🎉' is 2 UTF-16 units / 4 UTF-8 bytes; offsets must be UTF-16.
        let src = "x = '🎉'\ny = 1\n";
        let tokens = tokenize("python", src).unwrap();
        let y_pos = 10; // UTF-16 offset of 'y' (line 1 is 9 units + newline)
        let tok = tokens.iter().find(|t| t.start <= y_pos && y_pos < t.end);
        assert!(tok.is_some(), "no token covers 'y': {tokens:?}");
        // The emoji itself sits inside the string.
        let emoji = tokens.iter().find(|t| t.start <= 5 && 5 < t.end).unwrap();
        assert!(has_scope_prefix(&emoji.scopes, "string"));
    }

    #[test]
    fn recovers_after_a_panic() {
        tokenize("json", "{}").unwrap();
        let panicked = std::thread::spawn(|| {
            let _guard = REGISTRY.get().unwrap().lock();
            panic!("expected: poisons the registry lock");
        })
        .join();
        assert!(panicked.is_err());
        assert!(!tokenize("json", "{}").unwrap().is_empty());
    }

    #[test]
    fn all_grammars_load_and_tokenize() {
        // Smoke test: every bundled grammar must load and survive a snippet.
        let src = "hello world <tag> { \"key\": [1, 2] } // comment\n";
        for id in language_ids() {
            let tokens = tokenize(&id, src);
            assert!(tokens.is_ok(), "grammar {id} failed: {:?}", tokens.err());
        }
    }
}

#[cfg(test)]
mod parse_debug {
    #[test]
    fn all_grammars_parse() {
        for (id, _, compressed) in crate::textmate::grammar::RAW_GRAMMARS {
            let json = crate::textmate::grammar::decompress_grammar(compressed)
                .unwrap_or_else(|e| panic!("{id}: {e}"));
            if let Err(e) = serde_json::from_slice::<super::raw::RawGrammar>(&json) {
                panic!("{id}: {e}");
            }
        }
    }
}

#[cfg(test)]
mod perf {
    use std::time::{Duration, Instant};

    use super::grammar::Registry;
    use super::tokenizer::tokenize_source;

    const SAMPLES: &[(&str, &str)] = &[
        ("dart", include_str!("../../bench_samples/sample.dart.txt")),
        ("python", include_str!("../../bench_samples/sample.py")),
        ("typescript", include_str!("../../bench_samples/sample.ts")),
        ("cpp", include_str!("../../bench_samples/sample.cpp")),
        ("rust", include_str!("../../bench_samples/sample.rs.txt")),
        ("css", include_str!("../../bench_samples/sample.css")),
        ("vue", include_str!("../../bench_samples/sample.vue")),
        ("elixir", include_str!("../../bench_samples/sample.ex")),
        ("markdown", include_str!("../../bench_samples/sample.md")),
    ];

    fn median(mut times: Vec<Duration>) -> Duration {
        times.sort();
        times[times.len() / 2]
    }

    /// Per-language benchmark; run with:
    /// `cargo test --release perf_smoke -- --ignored --nocapture`
    ///
    /// * first: fresh registry (decompress + parse + compile + tokenize), what
    ///   the first code block of a language costs.
    /// * warm: the same snippet again, what each streaming update costs.
    /// * 500 lines: warm throughput on a long block.
    #[test]
    #[ignore]
    fn perf_smoke() {
        println!("{:<12}{:>12}{:>12}{:>12}", "language", "first ms", "warm ms", "500 ln ms");
        for (language, sample) in SAMPLES {
            let long: String =
                sample.lines().cycle().take(500).flat_map(|l| [l, "\n"]).collect();
            let (mut first, mut warm, mut bulk) = (vec![], vec![], vec![]);
            for _ in 0..7 {
                let t = Instant::now();
                let mut registry = Registry::default();
                let (scope, root) = registry.grammar_for_language(language).unwrap();
                assert!(!tokenize_source(&registry, root, &scope, sample).is_empty());
                first.push(t.elapsed());

                let t = Instant::now();
                tokenize_source(&registry, root, &scope, sample);
                warm.push(t.elapsed());

                tokenize_source(&registry, root, &scope, &long); // warm up
                let t = Instant::now();
                tokenize_source(&registry, root, &scope, &long);
                bulk.push(t.elapsed());
            }
            let ms = |v| median(v).as_secs_f64() * 1000.0;
            println!("{language:<12}{:>12.2}{:>12.2}{:>12.2}", ms(first), ms(warm), ms(bulk));
        }
    }
}
