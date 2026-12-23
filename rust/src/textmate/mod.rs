//! A TextMate grammar tokenization engine on top of Oniguruma.
//!
//! The engine follows vscode-textmate (with vscode-oniguruma) in code and
//! behavior, so its output can be diffed against the real thing. Grammars are
//! written and tested against VS Code, so matching it beats being "more
//! correct". Keep this list in sync with any deliberate difference.
//!
//! # Differences from vscode-textmate
//!
//! Deliberate, where vscode is buggy or unsafe:
//! * Patterns with `\K` never reuse a previous match on the same line
//!   (`regex.rs`). vscode-oniguruma reuses them, so it can return a stale
//!   match, as the reported start is not where the match began.
//! * Backreferences are escape-aware: in `\\1` (escaped backslash, then `1`)
//!   nothing is substituted. vscode's `/\\(\d+)/` substitutes it.
//! * A search that exceeds `RETRY_LIMIT` (1M) backtracking steps counts as no
//!   match (`regex.rs`). vscode uses Oniguruma's default of 10M, also treating
//!   it as no match, so a search needing 1M-10M steps matches only there.
//! * vscode ignores a rule's `disabled` flag; we skip the rule. Used by c,
//!   objective-c and objective-cpp, without changing any output.
//! * A pattern that fails to compile never matches, instead of throwing. The
//!   `all_regexes_compile` test keeps bundled grammars free of them.
//! * An embedded grammar is loaded wherever it is included. vscode misses
//!   includes inside captures, so shellsession commands can stay uncolored.
//! * Safety valves vscode lacks: `MAX_LINE_ITERATIONS` per line and
//!   `MAX_CAPTURE_DEPTH` for nested capture re-tokenization (`tokenizer.rs`).
//!
//! Without effect on output:
//! * Matches are reused on lines of any length; vscode-oniguruma only does so
//!   from 1000 bytes, and searches shorter lines with an `OnigRegSet`.
//! * The `\G` check that disables reuse skips escaped pairs, so `\\G` is
//!   reused; vscode-oniguruma's `hasGAnchor` does not skip them.
//!
//! Not implemented:
//! * Grammar `injections` (used mostly by svelte; also by bat, elixir,
//!   erlang, html and html-derivative).
//! * A capture's `contentName` when its text is re-tokenized, and vscode only
//!   merging a rule's own `repository` for rules without `begin`/`match`. No
//!   bundled grammar depends on either.
//! * `$base` as the outermost grammar: it is the current grammar's root here.
//!   Used by objective-c, objective-cpp and riscv, without changing any
//!   output when diffed against vscode.
//!
//! vscode behavior kept on purpose, although debatable:
//! * A capture with `patterns` is re-tokenized on the rule's scopes, not on an
//!   enclosing capture's, so `info` in scss `[data-kind="info"]` is not a
//!   string. Grammars work around it (vue repeats the enclosing scope in the
//!   inner name), so nesting them would double scopes.
//! * A match rule that matches empty also leaves the enclosing rule. Staying
//!   in it can get stuck, e.g. in a shell arithmetic expression.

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
    fn config_and_schema_languages() {
        for (language, src, needle, scope) in [
            ("dotenv", "PORT=8080\n", "PORT", "variable"),
            ("gdscript", "func run():\n", "func", "keyword"),
            ("glsl", "uniform vec3 c; // note\n", "note", "comment"),
            ("groovy", "def v = \"1.0\"\n", "1.0", "string"),
            ("hcl", "name = \"x1\"\n", "x1", "string"),
            ("latex", "\\textbf{bold}\n", "textbf", "support.function"),
            ("less", "@c: #333; // note\n", "note", "comment"),
            ("mermaid", "graph TD\n  A --> B\n", "graph", "keyword"),
            ("nix", "{ name = \"dev\"; }\n", "dev", "string"),
            ("prisma", "model User {\n}\n", "model", "storage.type"),
            ("proto", "message User {}\n", "message", "keyword"),
            ("solidity", "contract Token {}\n", "contract", "storage.type"),
            ("terraform", "name = \"x1\"\n", "x1", "string"),
        ] {
            let tokens = tokenize(language, src).unwrap();
            let scopes = scopes_at(&tokens, src, needle);
            assert!(has_scope_prefix(&scopes, scope), "{language}: {scopes:?}");
        }
    }

    #[test]
    fn component_tags_are_not_invalid() {
        for (language, src) in [
            ("vue", "<template>\n  <MyCard title=\"x\">hi</MyCard>\n</template>\n"),
            ("markdown", "<MyCard title=\"x\">hi</MyCard>\n"),
        ] {
            let tokens = tokenize(language, src).unwrap();
            let scopes = scopes_at(&tokens, src, "MyCard");
            assert!(has_scope_prefix(&scopes, "entity.name.tag"), "{language}: {scopes:?}");
            assert!(!has_scope_prefix(&scopes, "invalid"), "{language}: {scopes:?}");
        }
    }

    #[test]
    fn rules_with_only_missing_includes_are_dropped() {
        // awk's regex rule only includes `source.regexp`, which isn't bundled.
        // Keeping it would turn every division into an unterminated regex.
        let src = "{ x = a / b; print x }\n";
        let tokens = tokenize("awk", src).unwrap();
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "/"), "keyword.operator"));
        assert!(has_scope_prefix(&scopes_at(&tokens, src, "print"), "keyword"));
    }

    #[test]
    fn named_nested_captures_follow_vscode() {
        // vue names the inner capture `string.quoted.double.html` itself, so
        // building it on the enclosing capture would list the scope twice.
        let src = "<script setup lang=\"ts\">\n</script>\n";
        let tokens = tokenize("vue", src).unwrap();
        let scopes = scopes_at(&tokens, src, "ts\"");
        let strings = scopes.iter().filter(|s| *s == "string.quoted.double.html").count();
        assert_eq!(strings, 1, "{scopes:?}");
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
