use std::collections::HashMap;

use flutter_rust_bridge::frb;

use crate::textmate;

/// A run of source text with the TextMate scopes that apply to it.
///
/// Offsets are UTF-16 code units into the source string passed to
/// [`tokenize`], so they can be used directly as Dart string indices.
pub struct Token {
    pub start: u32,
    pub end: u32,
    /// Index into [`TokenizeResult::scope_stacks`].
    pub scope_stack_index: u32,
}

/// The result of [`tokenize`].
pub struct TokenizeResult {
    pub tokens: Vec<Token>,
    /// Every distinct scope stack, outermost scope first
    /// (e.g. `["source.dart", "string.interpolated.dart"]`). Tokens share
    /// them, so each is sent to Dart and matched against the theme only once.
    pub scope_stacks: Vec<Vec<String>>,
}

/// Tokenizes `source` using the bundled TextMate grammar for `language`.
///
/// `language` must be a canonical grammar id (a file stem from
/// `assets/grammars`, e.g. `dart`, `cpp`); alias resolution (`py` -> `python`)
/// happens on the Dart side. Runs on a worker thread; grammars are compiled
/// lazily and cached for the process lifetime.
pub fn tokenize(language: String, source: String) -> anyhow::Result<TokenizeResult> {
    let mut ids = HashMap::new();
    let mut scope_stacks = Vec::new();
    let mut tokens = Vec::new();
    for t in textmate::tokenize(&language, &source)? {
        let scope_stack_index = *ids.entry(t.scopes).or_insert_with_key(|scopes| {
            scope_stacks.push(scopes.clone());
            scope_stacks.len() as u32 - 1
        });
        tokens.push(Token { start: t.start, end: t.end, scope_stack_index });
    }
    Ok(TokenizeResult { tokens, scope_stacks })
}

/// Canonical ids of all bundled grammars.
#[frb(sync)]
pub fn supported_languages() -> Vec<String> {
    textmate::language_ids()
}
