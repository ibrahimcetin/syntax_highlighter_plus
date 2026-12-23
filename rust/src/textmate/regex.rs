//! Lazy-compiled Oniguruma regex with `\A` / `\G` anchor variants.
//!
//! TextMate grammars use `\A` (start of document) and `\G` (position where the
//! enclosing begin match ended). Because we feed Oniguruma one line at a time
//! and search from arbitrary positions, those anchors are only *sometimes*
//! valid. Like vscode-textmate we pre-substitute the anchors with a
//! never-matching character (U+FFFF) in the variants where they must not
//! match, and cache up to four compiled variants per pattern.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use onig::{MatchParam, Regex, RegexOptions, Region, SearchOptions, Syntax};

/// Identifies one string being tokenized, so a regex can tell whether its
/// remembered match belongs to it. Unique for the process lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineId(u64);

impl LineId {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        LineId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Group ranges (byte offsets into the searched line) of a successful match.
#[derive(Debug, Clone)]
pub struct MatchResult {
    /// `groups[0]` is the overall match; entries are `None` for groups that
    /// did not participate.
    pub groups: Vec<Option<(usize, usize)>>,
}

impl MatchResult {
    pub fn start(&self) -> usize {
        self.groups[0].unwrap().0
    }
    pub fn end(&self) -> usize {
        self.groups[0].unwrap().1
    }
    pub fn group(&self, i: usize) -> Option<(usize, usize)> {
        self.groups.get(i).copied().flatten()
    }
}

/// Outcome of the latest search, reused while tokenizing the same line.
#[derive(Debug)]
struct LastSearch {
    line_id: LineId,
    /// Variant that was searched, as indexed in `RegexState::variants`.
    idx: usize,
    from: usize,
    result: Option<Arc<MatchResult>>,
}

#[derive(Debug, Default)]
struct RegexState {
    /// Compiled variants indexed by `allow_a as usize | (allow_g as usize) << 1`.
    /// `Some(Err(()))` marks a pattern that failed to compile (never matches).
    variants: [Option<Result<Regex, ()>>; 4],
    last: Option<LastSearch>,
}

#[derive(Debug)]
pub struct RegexSrc {
    source: String,
    has_a: bool,
    has_g: bool,
    /// `\K` makes the reported start differ from where the match began, so
    /// its matches are never reused.
    has_k: bool,
    state: Mutex<RegexState>,
}

impl RegexSrc {
    pub fn new(source: &str) -> Self {
        let (has_a, has_g, has_k) = scan_anchors(source);
        RegexSrc {
            source: replace_end_anchor(source),
            has_a,
            has_g,
            has_k,
            state: Mutex::default(),
        }
    }

    /// Whether the pattern references begin-match backreferences (`\1`…),
    /// which means it must be re-resolved per begin match.
    pub fn has_back_references(source: &str) -> bool {
        let bytes = source.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b'\\' {
                if bytes[i + 1].is_ascii_digit() {
                    return true;
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        false
    }

    /// Replaces `\1`…`\9` with the (regex-escaped) text captured by the begin
    /// match, producing a concrete end/while pattern for a stack frame.
    pub fn resolve_back_references(source: &str, line: &str, m: &MatchResult) -> String {
        let bytes = source.as_bytes();
        let mut out = String::with_capacity(source.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                let digits = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
                if digits > 0 {
                    let group = source[i + 1..i + 1 + digits].parse().unwrap_or(usize::MAX);
                    if let Some((s, e)) = m.group(group) {
                        escape_regex_into(&line[s..e], &mut out);
                    }
                    i += 1 + digits;
                    continue;
                }
                let next = source[i + 1..].chars().next().unwrap();
                out.push('\\');
                out.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
            // Source is valid UTF-8; copy the full char.
            let ch = source[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    /// Searches `line` starting at byte offset `from`.
    ///
    /// * `allow_a` — whether `\A` may match (first line of the document).
    /// * `allow_g` — whether `\G` may match (i.e. `from` equals the anchor
    ///   position). When allowed, `\G` anchors to `from` because Oniguruma
    ///   binds `\G` to the search start position.
    ///
    /// `line_id` must be unique to `line`. The same patterns are searched
    /// again after every token, so a previous match that is still ahead (or
    /// the lack of one) is reused, like vscode-oniguruma's per-regex cache.
    /// Not for variants with a live `\G`, which depends on `from`.
    pub fn search(
        &self,
        line: &str,
        line_id: LineId,
        from: usize,
        allow_a: bool,
        allow_g: bool,
    ) -> Option<Arc<MatchResult>> {
        // Collapse to a single variant when the pattern has no such anchor.
        let allow_a = allow_a || !self.has_a;
        let allow_g = allow_g || !self.has_g;
        let idx = (allow_a as usize) | ((allow_g as usize) << 1);

        let reusable = !self.has_k && !(self.has_g && allow_g);

        let mut state = self.state.lock().unwrap();
        if let Some(last) = state.last.as_ref().filter(|l| {
            reusable && l.line_id == line_id && l.idx == idx && l.from <= from
        }) {
            match &last.result {
                None => return None,
                Some(m) if m.start() >= from => return Some(m.clone()),
                Some(_) => {}
            }
        }

        let regex = state.variants[idx]
            .get_or_insert_with(|| compile(&self.variant_source(allow_a, allow_g)));
        let result = match regex {
            Ok(regex) => run(regex, line, from).map(Arc::new),
            Err(()) => None,
        };
        if reusable {
            state.last = Some(LastSearch { line_id, idx, from, result: result.clone() });
        }
        result
    }

    /// Compile error for this pattern, if any. `search` treats such patterns
    /// as never matching, so tests use this to surface them.
    #[cfg(test)]
    pub fn compile_error(&self) -> Option<String> {
        Regex::with_options(
            &self.source,
            RegexOptions::REGEX_OPTION_CAPTURE_GROUP,
            Syntax::default(),
        )
        .err()
        .map(|e| format!("{e}: {}", self.source.chars().take(120).collect::<String>()))
    }

    fn variant_source(&self, allow_a: bool, allow_g: bool) -> String {
        if allow_a && allow_g {
            return self.source.clone();
        }
        let bytes = self.source.as_bytes();
        let mut out = String::with_capacity(self.source.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                let next = self.source[i + 1..].chars().next().unwrap();
                if (next == 'A' && !allow_a) || (next == 'G' && !allow_g) {
                    out.push('\u{FFFF}'); // never present in valid text
                } else {
                    out.push('\\');
                    out.push(next);
                }
                i += 1 + next.len_utf8();
                continue;
            }
            let ch = self.source[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
}

/// Retries allowed per match attempt. Oniguruma's default of 10 million takes
/// ~100 ms to give up; bundled grammars stay below 100 thousand on real code.
const RETRY_LIMIT: u32 = 1_000_000;

/// Runs one search. Oniguruma gives up with an error on excessive
/// backtracking; that counts as no match. (`Regex::search_with_options`
/// would panic instead.)
fn run(regex: &Regex, line: &str, from: usize) -> Option<MatchResult> {
    let mut region = Region::new();
    let mut param = MatchParam::default();
    param.set_retry_limit_in_match(RETRY_LIMIT);
    regex
        .search_with_param(
            line,
            from,
            line.len(),
            SearchOptions::SEARCH_OPTION_NONE,
            Some(&mut region),
            param,
        )
        .ok()
        .flatten()?;
    let groups = (0..region.len()).map(|i| region.pos(i)).collect();
    Some(MatchResult { groups })
}

fn compile(pattern: &str) -> Result<Regex, ()> {
    Regex::with_options(
        pattern,
        RegexOptions::REGEX_OPTION_CAPTURE_GROUP,
        Syntax::default(),
    )
    .map_err(|_| ())
}

/// Rewrites `\z` (end of text) so it matches at the end of a line, but not
/// next to the `\n` we append to it. Same substitution as vscode-textmate.
fn replace_end_anchor(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars();
    while let Some(ch) = chars.next() {
        match (ch, if ch == '\\' { chars.next() } else { None }) {
            (_, Some('z')) => out.push_str(r"$(?!\n)(?<!\n)"),
            (_, Some(next)) => out.extend([ch, next]),
            (_, None) => out.push(ch),
        }
    }
    out
}

fn scan_anchors(source: &str) -> (bool, bool, bool) {
    let bytes = source.as_bytes();
    let (mut has_a, mut has_g, mut has_k) = (false, false, false);
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'\\' {
            match bytes[i + 1] {
                b'A' => has_a = true,
                b'G' => has_g = true,
                b'K' => has_k = true,
                _ => {}
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    (has_a, has_g, has_k)
}

fn escape_regex_into(text: &str, out: &mut String) {
    for ch in text.chars() {
        if "\\^$*+?()[]{}|.-".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(
        re: &RegexSrc,
        line: &str,
        id: LineId,
        from: usize,
        allow_a: bool,
        allow_g: bool,
    ) -> Option<usize> {
        re.search(line, id, from, allow_a, allow_g).map(|m| m.start())
    }

    #[test]
    fn reuses_matches_only_when_valid() {
        let re = RegexSrc::new("b");
        let id = LineId::next();
        let at = |line, id, from| start(&re, line, id, from, false, false);
        assert_eq!(at("abab", id, 0), Some(1));
        assert_eq!(at("abab", id, 1), Some(1)); // still ahead
        assert_eq!(at("abab", id, 2), Some(3)); // passed: search again
        assert_eq!(at("abab", id, 0), Some(1)); // earlier position
        assert_eq!(at("aaab", LineId::next(), 0), Some(3)); // other line
    }

    #[test]
    fn does_not_reuse_matches_across_anchor_variants() {
        // `\G` that may match depends on the position: always search again.
        let re = RegexSrc::new(r"\Gb");
        let id = LineId::next();
        let at = |from, allow_g| start(&re, "abab", id, from, false, allow_g);
        assert_eq!(at(0, false), None); // remembered as "no match"
        assert_eq!(at(0, true), None);
        assert_eq!(at(1, true), Some(1));
        assert_eq!(at(2, true), None);
        assert_eq!(at(3, true), Some(3));

        // `\A` allowed and not allowed are different patterns.
        let re = RegexSrc::new(r"\Aa");
        let id = LineId::next();
        assert_eq!(start(&re, "ab", id, 0, false, false), None);
        assert_eq!(start(&re, "ab", id, 0, true, false), Some(0));
    }

    #[test]
    fn does_not_reuse_matches_with_keep() {
        // From 0 this matches "ab" but reports 1, the start of "b". From 1
        // that "a" is behind us, so the next match is the one at 3.
        let re = RegexSrc::new(r"a\Kb");
        let id = LineId::next();
        assert_eq!(start(&re, "abab", id, 0, false, false), Some(1));
        assert_eq!(start(&re, "abab", id, 1, false, false), Some(3));
    }

    #[test]
    fn excessive_backtracking_is_no_match() {
        // Each "ab" can match two ways, so this backtracks exponentially. The
        // trailing "c" stops Oniguruma from rejecting the line up front.
        let re = RegexSrc::new(r"(a|b|ab)*\1c");
        let line = "ab".repeat(40) + " c";
        let raw = compile(&re.source).unwrap();
        let error = raw.search_with_param(
            line.as_str(), 0, line.len(), SearchOptions::SEARCH_OPTION_NONE, None,
            MatchParam::default(),
        );
        assert!(error.is_err(), "pattern no longer hits the retry limit");
        assert!(re.search(&line, LineId::next(), 0, true, true).is_none());
    }
}
