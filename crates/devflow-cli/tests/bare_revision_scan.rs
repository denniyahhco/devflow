//! Scans that keep a bare branch name out of git's revision arguments (56 D-14, #207).
//!
//! Git reads a bare name as a tag, or as a ref directly under `refs/`, before it reads it
//! as a branch. So production code hands git a branch as a `Revision`, which spells the
//! full ref, and the first scan reports every revision argument it cannot trace to one. The
//! second pins the functions that read a base name or the phase branch prefix, so a new
//! one is looked at before it lands.
//!
//! The scan reads text, not types. It sees argument lists that start with a git verb, what
//! is chained or pushed onto them, and the arguments of the [`SINKS`]. A verb that no list
//! here names is reported in a call it can tell is git's: a list given to `git_command(..)`,
//! `git_read(..)` or another function of such a name. Elsewhere, as in a list kept in a
//! variable, only the verbs in [`UNSUPPORTED_VERBS`] are.
//!
//! Known blind spots:
//! - a list elsewhere whose verb is in no list here, or is no literal;
//! - a variable that is given another value after its `let`;
//! - an option built in a variable for `branch` or `tag` (`let only = format!("--merged=..")`),
//!   and a revision that is the value of a `commit` option, such as `--fixup`;
//! - a name in the refspec of a `push`.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The workspace root: two levels above this crate's manifest.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the crate sits two levels below the workspace root")
        .to_path_buf()
}

/// Files that are compiled for tests only, whole.
const TEST_ONLY: &[&str] = &[
    "devflow-cli/src/test_support.rs",
    "devflow-core/src/doc_check.rs",
    "devflow-core/src/fixture_scan.rs",
    "devflow-core/src/test_support.rs",
];

/// The sources of both crates as (path below `crates/`, text), without [`TEST_ONLY`].
fn production_sources() -> Vec<(String, String)> {
    let crates = workspace_root().join("crates");
    let mut pending = vec![
        crates.join("devflow-core/src"),
        crates.join("devflow-cli/src"),
    ];
    let mut sources = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a source directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path.strip_prefix(&crates).expect("below crates/");
                let name = name.display().to_string();
                if !TEST_ONLY.contains(&name.as_str()) {
                    sources.push((name, std::fs::read_to_string(&path).expect("a source")));
                }
            }
        }
    }
    sources.sort();
    sources
}

/// One revision argument that the scan cannot trace to a `Revision`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    line: usize,
    function: String,
    argument: String,
}

/// Functions that pass a `&str` parameter on to git as a revision, with the positions of
/// those arguments. The parameter is in [`ALLOWED`]; what a caller passes is judged here.
const SINKS: &[(&str, &[usize])] = &[
    ("Revision::commit", &[0]),
    ("blob_at", &[1]),
    ("fast_forward_base_ref", &[2, 3]),
    ("path_changed", &[1, 2]),
    ("read_commit_refs", &[1]),
    ("ref_is_ancestor", &[1, 2]),
    ("resolve", &[0]),
    ("rev_count", &[0]),
    ("worktree::add", &[3]),
];

/// Global git options that can come before the verb, and whether each takes a value.
const GLOBAL_OPTIONS: &[(&str, bool)] = &[
    ("-c", true),
    ("-C", true),
    ("--literal-pathspecs", false),
    ("--no-literal-pathspecs", false),
    ("--no-optional-locks", false),
    ("--no-pager", false),
];

/// Verbs whose every argument before `--` can be a revision. `show-ref`, `symbolic-ref` and
/// `update-ref` take only full refs, which is what the scan asks for, and the patterns of
/// `for-each-ref` are full refs too.
const REVISION_VERBS: &[&str] = &[
    "archive",
    "cat-file",
    "cherry-pick",
    "describe",
    "diff",
    "diff-tree",
    "fetch",
    "for-each-ref",
    "log",
    "ls-tree",
    "merge",
    "merge-base",
    "merge-tree",
    "name-rev",
    "notes",
    "rebase",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "show",
    "show-ref",
    "symbolic-ref",
    "update-ref",
];

/// Verbs that take no revision, or none that production code gives them. `push` takes a
/// branch by its plain name.
const NO_REVISION_VERBS: &[&str] = &[
    "add",
    "check-ignore",
    "check-ref-format",
    "commit",
    "config",
    "init",
    "ls-files",
    "push",
    "remote",
    "status",
];

/// Verbs that [`Production::revision_slots`] reads by their options.
const VERBS_WITH_FORMS: &[&str] = &["branch", "checkout", "switch", "tag", "worktree"];

/// Verbs that take a revision and that production code does not use, so nothing here says
/// where. They are reported wherever a list starts with one.
const UNSUPPORTED_VERBS: &[&str] = &[
    "am",
    "annotate",
    "bisect",
    "blame",
    "bundle",
    "cherry",
    "commit-tree",
    "diff-files",
    "diff-index",
    "difftool",
    "fast-export",
    "filter-branch",
    "format-patch",
    "grep",
    "merge-file",
    "pack-objects",
    "pull",
    "range-diff",
    "read-tree",
    "replace",
    "replay",
    "request-pull",
    "send-email",
    "shortlog",
    "show-branch",
    "stash",
    "submodule",
    "subtree",
    "verify-commit",
    "verify-tag",
    "whatchanged",
];

/// Options of `branch` and `tag` whose value is a revision.
const FILTERS: &[&str] = &[
    "--merged",
    "--no-merged",
    "--contains",
    "--no-contains",
    "--points-at",
];

/// The production part of a source: up to its first `mod tests {` line, twice, byte for
/// byte the same length. `code` has its comments blanked; `mask` also the contents of its
/// strings and character literals, so a bracket or a name in it is always code.
struct Production {
    code: String,
    mask: String,
    functions: Vec<(String, Range<usize>)>,
}

/// An argument list that starts with a git verb, or with what stands in its place.
struct GitList {
    verb: Argument,
    arguments: Vec<Argument>,
}

/// One argument in a git argument list: where it is, and its text when it is one literal.
#[derive(Debug, Clone)]
struct Argument {
    at: Range<usize>,
    literal: Option<String>,
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// The end of the literal that starts at `at` in `bytes`, past its closing quote, with
/// the range of its contents. `None` when no string or character literal starts there.
fn literal_end(bytes: &[u8], at: usize) -> Option<(Range<usize>, usize)> {
    let escaped_end = |from: usize, quote: u8| {
        let mut index = from;
        while index < bytes.len() && bytes[index] != quote {
            index += if bytes[index] == b'\\' { 2 } else { 1 };
        }
        index.min(bytes.len().saturating_sub(1))
    };
    match bytes[at] {
        b'"' => {
            let end = escaped_end(at + 1, b'"');
            Some((at + 1..end, end + 1))
        }
        b'r' => {
            let hashes = bytes[at + 1..].iter().take_while(|b| **b == b'#').count();
            let open = at + 1 + hashes;
            let word_before = at > 0 && is_word(bytes[at - 1]) && bytes[at - 1] != b'b';
            if word_before || bytes.get(open) != Some(&b'"') {
                return None;
            }
            let close = [&b"\""[..], &vec![b'#'; hashes]].concat();
            let length = bytes[open + 1..]
                .windows(close.len())
                .position(|window| window == close)
                .expect("a raw string that ends");
            let end = open + 1 + length;
            Some((open + 1..end, end + close.len()))
        }
        // A character literal, or else a lifetime.
        b'\'' => {
            let end = if bytes.get(at + 1) == Some(&b'\\') {
                escaped_end(at + 1, b'\'')
            } else {
                let width = (at + 2..bytes.len()).find(|i| bytes[*i] & 0xC0 != 0x80)?;
                (bytes[width] == b'\'').then_some(width)?
            };
            Some((at + 1..end, end + 1))
        }
        _ => None,
    }
}

impl Production {
    fn new(source: &str) -> Self {
        let cut = source.find("mod tests {").unwrap_or(source.len());
        let mut code = source.as_bytes()[..cut].to_vec();
        let mut mask = code.clone();
        let blank = |bytes: &mut [u8], range: Range<usize>| {
            for byte in &mut bytes[range] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        };
        let mut at = 0;
        while at < code.len() {
            if code[at..].starts_with(b"//") {
                let length = code[at..].iter().position(|b| *b == b'\n');
                let end = length.map_or(code.len(), |length| at + length);
                blank(&mut code, at..end);
                blank(&mut mask, at..end);
                at = end;
            } else if let Some((contents, end)) = literal_end(&code, at) {
                blank(&mut mask, contents);
                at = end;
            } else {
                at += 1;
            }
        }
        let mut production = Self {
            code: String::from_utf8(code).expect("whole characters blanked"),
            mask: String::from_utf8(mask).expect("whole characters blanked"),
            functions: Vec::new(),
        };
        production.functions = production.find_functions();
        production
    }

    /// Every function that has a body, as its name and the range from its name to the
    /// closing brace.
    fn find_functions(&self) -> Vec<(String, Range<usize>)> {
        let mut functions = Vec::new();
        for at in self.words("fn", 0..self.mask.len()) {
            let start = at + "fn ".len();
            let name: String = self.mask[start..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let end = self.next_at_depth_0(start, |byte| matches!(byte, b'{' | b';'));
            if !name.is_empty() && self.mask.as_bytes().get(end) == Some(&b'{') {
                functions.push((name, start..self.closing(end) + 1));
            }
        }
        functions
    }

    /// The positions in `range` where `word` stands as a whole word of code.
    fn words(&self, word: &str, range: Range<usize>) -> Vec<usize> {
        let bytes = self.mask.as_bytes();
        self.mask[range.clone()]
            .match_indices(word)
            .map(|(at, _)| at + range.start)
            .filter(|at| *at == 0 || !is_word(bytes[at - 1]))
            .filter(|at| !bytes.get(at + word.len()).is_some_and(|b| is_word(*b)))
            .collect()
    }

    /// The first byte from `from` that `wanted` takes, outside brackets opened after
    /// `from`; the end of the text when there is none.
    fn next_at_depth_0(&self, from: usize, wanted: impl Fn(u8) -> bool) -> usize {
        let mut depth = 0usize;
        for (index, byte) in self.mask.bytes().enumerate().skip(from) {
            if depth == 0 && wanted(byte) {
                return index;
            }
            match byte {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        self.mask.len()
    }

    /// The position of the bracket that closes the one at `open`.
    fn closing(&self, open: usize) -> usize {
        self.next_at_depth_0(open + 1, |byte| matches!(byte, b')' | b']' | b'}'))
    }

    /// The comma-separated arguments inside the brackets that open at `open`.
    fn arguments(&self, open: usize) -> Vec<Argument> {
        let close = self.closing(open);
        let mut arguments = Vec::new();
        let mut start = open + 1;
        while start < close {
            let end = self.next_at_depth_0(start, |byte| byte == b',').min(close);
            arguments.extend(self.argument(start..end));
            start = end + 1;
        }
        arguments
    }

    /// `range` without the space around it, or `None` when nothing is left.
    fn argument(&self, range: Range<usize>) -> Option<Argument> {
        let text = &self.code[range.clone()];
        let start = range.start + (text.len() - text.trim_start().len());
        let at = start..start + text.trim().len();
        let bytes = self.code.as_bytes();
        let literal = (at.start < at.end)
            .then(|| literal_end(bytes, at.start))
            .flatten()
            .filter(|(_, end)| *end == at.end)
            .map(|(contents, _)| self.code[contents].to_string());
        (!at.is_empty()).then_some(Argument { at, literal })
    }

    fn line(&self, at: usize) -> usize {
        self.mask[..at].matches('\n').count() + 1
    }

    /// The innermost function around `at`, or an empty name outside every function.
    fn function(&self, at: usize) -> (&str, Range<usize>) {
        self.functions
            .iter()
            .rfind(|(_, range)| range.contains(&at))
            .map_or(("", 0..self.mask.len()), |(name, range)| {
                (name, range.clone())
            })
    }

    fn finding(&self, at: &Range<usize>) -> Finding {
        let argument = self.code[at.clone()].split_whitespace();
        Finding {
            line: self.line(at.start),
            function: self.function(at.start).0.to_string(),
            argument: argument.collect::<Vec<_>>().join(" "),
        }
    }

    /// The arguments that `.arg(..)` and `.args(..)` calls chained from `at` on add, the
    /// closing brackets before them skipped.
    fn chained(&self, mut at: usize) -> Vec<Argument> {
        let mut arguments = Vec::new();
        loop {
            let rest = self.mask[at..].trim_start_matches(|c: char| c == ')' || c.is_whitespace());
            at = self.mask.len() - rest.len();
            let Some(name) = [".args(", ".arg("].iter().find(|n| rest.starts_with(**n)) else {
                return arguments;
            };
            let open = at + name.len() - 1;
            arguments.extend(self.added(open));
            at = self.closing(open) + 1;
        }
    }

    /// The arguments a call that opens at `open` adds to a list: the items of a list
    /// written there, or the one value.
    fn added(&self, open: usize) -> Vec<Argument> {
        self.arguments(open)
            .into_iter()
            .flat_map(|argument| {
                let text = &self.mask[argument.at.clone()];
                if text.trim_start_matches('&').starts_with('[') {
                    self.arguments(argument.at.start + text.find('[').expect("just seen"))
                } else {
                    vec![argument]
                }
            })
            .collect()
    }

    /// The arguments added later to the variable that the statement around `at` binds or
    /// calls: `args.push(..)`, `args.extend(..)`, `command.arg(..)`, `command.args(..)`.
    fn added_later(&self, at: usize) -> Vec<Argument> {
        let statement = self.mask[..at]
            .rfind([';', '{', '}'])
            .map_or(0, |before| before + 1);
        let text = self.mask[statement..at].trim_start();
        let name = text.strip_prefix("let mut ").unwrap_or(text);
        let name = name
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or_default();
        if name.is_empty() || matches!(name, "let" | "if" | "match" | "return") {
            return Vec::new();
        }
        let bytes = self.mask.as_bytes();
        let end = self.function(at).1.end;
        self.words(name, at..end)
            .into_iter()
            .flat_map(|used| {
                let method = used + name.len();
                [".push(", ".extend(", ".arg(", ".args("]
                    .iter()
                    .filter(|call| bytes[method..].starts_with(call.as_bytes()))
                    .flat_map(|call| self.added(method + call.len() - 1))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The position of the bracket that the one at `at` is directly inside of.
    fn enclosing(&self, at: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (index, byte) in self.mask.bytes().enumerate().take(at).rev() {
            match byte {
                b')' | b']' | b'}' => depth += 1,
                b'(' | b'[' | b'{' if depth == 0 => return Some(index),
                b'(' | b'[' | b'{' => depth -= 1,
                _ => {}
            }
        }
        None
    }

    /// Whether the list or the one argument that opens at `open` is what a git call starts
    /// with: the first `.args(..)` or `.arg(..)` on a new git command, or the first list
    /// given to a function whose name says git.
    fn starts_a_git_call(&self, open: usize) -> bool {
        let is_argument = self.mask[..open].ends_with(".arg");
        let call = if is_argument {
            Some(open)
        } else {
            self.enclosing(open)
        };
        let Some(call) = call.filter(|call| self.mask[*call..].starts_with('(')) else {
            return false;
        };
        let name_end = self.mask[..call].trim_end().len();
        let name = self.mask[..name_end]
            .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
            .len();
        let (before, name) = (&self.mask[..name], &self.mask[name..name_end]);
        if matches!(name, "arg" | "args") {
            let made = before.trim_end_matches('.').trim_end();
            let Some(made_open) = made
                .ends_with(')')
                .then(|| self.enclosing(made.len() - 1))
                .flatten()
            else {
                return false;
            };
            return self.mask[..made_open].ends_with("git_command")
                || (self.mask[..made_open].ends_with("hermetic_command")
                    && self.code[made_open..].starts_with("(\"git\""));
        }
        let says_git = name == "git" || name.starts_with("git_") || name.ends_with("_git");
        let is_list = |argument: &Argument| {
            let text = self.mask[argument.at.clone()].trim_start_matches('&');
            text.starts_with('[') || text.starts_with("vec![")
        };
        says_git
            && !before.ends_with("fn ")
            && self
                .arguments(call)
                .iter()
                .find(|argument| is_list(argument))
                .is_some_and(|argument| argument.at.contains(&open))
    }

    /// Every argument list in the source that starts with a git verb, and every other list
    /// that is given to git.
    fn git_lists(&self) -> Vec<GitList> {
        let mut lists = Vec::new();
        let opens = self
            .mask
            .match_indices(['[', '('])
            .filter(|(at, open)| *open == "[" || self.mask[..*at].ends_with(".arg"));
        for (open, _) in opens {
            let mut arguments = self.arguments(open);
            let given_to_git = self.starts_a_git_call(open);
            let Some(verb) = verb_position(&arguments) else {
                continue;
            };
            let name = arguments[verb].literal.as_deref();
            if !given_to_git && !name.is_some_and(is_git_verb) {
                continue;
            }
            arguments.extend(self.chained(self.closing(open) + 1));
            arguments.extend(self.added_later(open));
            let after = arguments.split_off(verb + 1);
            let verb = arguments.swap_remove(verb);
            lists.push(GitList {
                verb,
                arguments: after,
            });
        }
        lists
    }

    /// Whether the expression at `at` is certain not to be a bare branch name.
    fn is_revision(&self, at: Range<usize>) -> bool {
        let Some(Argument { mut at, literal }) = self.argument(at) else {
            return false;
        };
        if let Some(text) = literal {
            return !names_a_branch(&text);
        }
        at.start += self.mask[at.clone()].len()
            - self.mask[at.clone()].trim_start_matches(['&', '*']).len();
        while let Some(plain) = [
            ".as_str()",
            ".clone()",
            ".to_string()",
            ".to_owned()",
            ".as_ref()",
        ]
        .iter()
        .find_map(|suffix| self.mask[at.clone()].strip_suffix(suffix))
        {
            at.end = at.start + plain.len();
        }
        let text = &self.mask[at.clone()];
        let called = |name: &str| {
            text.find(name)
                .map(|found| at.start + found + name.len() - 1)
                .is_some_and(|open| self.closing(open) + 1 == at.end)
        };
        if called(".range_to(") {
            return true;
        }
        if text.starts_with("Revision::") {
            // `Revision::commit` is a sink of its own.
            return called("(");
        }
        if text.starts_with("format!(") && called("format!(") {
            return self.is_revision_text(at.start + "format!".len());
        }
        if !text.is_empty() && text.bytes().all(is_word) {
            return self.is_a_revisions_name(text, at.start);
        }
        false
    }

    /// Whether `name`, used at `at`, is a constant that is no branch's name, or is bound to a
    /// `Revision`.
    fn is_a_revisions_name(&self, name: &str, at: usize) -> bool {
        let is_constant = name.starts_with(|c: char| c.is_ascii_uppercase())
            && !name.contains(|c: char| c.is_ascii_lowercase());
        if !is_constant {
            return self.is_bound_to_a_revision(name, at);
        }
        !matches!(name, "DEVELOP" | "MAIN" | "FEATURE_PREFIX")
    }

    /// Whether the last binding of `name` before `at`, in the function around it, is a
    /// `Revision` or an expression [`Self::is_revision`] takes.
    fn is_bound_to_a_revision(&self, name: &str, at: usize) -> bool {
        let start = self.function(at).1.start;
        for found in self.words(name, start..at).into_iter().rev() {
            let before = self.mask[start..found].trim_end();
            let after = self.mask[found + name.len()..].trim_start();
            let kind = after.strip_prefix(':').filter(|k| !k.starts_with(':'));
            let is_let = ["let", "let mut"].iter().any(|word| {
                before
                    .strip_suffix(word)
                    .is_some_and(|rest| !rest.bytes().next_back().is_some_and(is_word))
            });
            if is_let {
                let equals = self.next_at_depth_0(found, |byte| matches!(byte, b'=' | b';'));
                let end = self.next_at_depth_0(found, |byte| byte == b';');
                return equals < end && self.is_revision(equals + 1..end);
            }
            if let Some(kind) = kind {
                let kind = kind.trim_start().trim_start_matches('&');
                return kind
                    .strip_prefix("Revision")
                    .is_some_and(|rest| rest.starts_with([',', ')', '|', '\n']));
            }
            if before.ends_with("MeasureStart::At {") {
                return true;
            }
            if self.is_in_a_pattern(start, found, found + name.len()) {
                return false;
            }
        }
        false
    }

    /// Whether the name at `from..to`, in the function that starts at `start`, is bound
    /// there by a pattern: of a `let`, a `for`, a closure or a `match` arm. What it is
    /// bound to is not known.
    fn is_in_a_pattern(&self, start: usize, from: usize, to: usize) -> bool {
        let since = |word: &str| {
            let last = self.words(word, start..from).pop()?;
            Some(&self.mask[last + word.len()..from])
        };
        let in_let = since("let").is_some_and(|text| !text.contains(['=', ';']));
        let in_for = since("for").is_some_and(|text| {
            let mut words = text.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            !text.contains(['{', ';']) && !words.any(|word| word == "in")
        });
        in_let || in_for || self.is_in_closure_parameters(from, to) || self.is_in_an_arm(to)
    }

    /// Whether the name at `from..to` stands between the bars of a closure's parameters.
    fn is_in_closure_parameters(&self, from: usize, to: usize) -> bool {
        let is_pattern = |c: char| c.is_alphanumeric() || "_&,.:<>() \n".contains(c);
        let before = self.mask[..from].trim_end_matches(is_pattern);
        let after = self.mask[to..].trim_start_matches(is_pattern);
        let Some(outside) = before.strip_suffix('|') else {
            return false;
        };
        // The first bar of a closure follows a bracket, a comma or an equals sign. After a
        // value or a second bar it is an operator.
        let outside = outside.trim_end();
        after.starts_with('|')
            && (outside.ends_with(['(', ',', '=', '{', ';']) || outside.ends_with("move"))
    }

    /// Whether the name that ends at `to` is in the pattern of a `match` arm: from there to
    /// the `=>` come only the rest of the pattern and a guard. A comma or a new word outside
    /// the brackets around the name starts the next arm.
    fn is_in_an_arm(&self, to: usize) -> bool {
        let mut at = to;
        // Whether a comma was passed that no closing bracket came after.
        let mut comma = false;
        loop {
            let rest = &self.mask[at..];
            let space = rest.len() - rest.trim_start().len();
            let rest = rest.trim_start();
            at += space;
            if rest.starts_with("=>") {
                return !comma;
            }
            if rest.starts_with("if ") && !comma {
                let ends = |byte| matches!(byte, b'{' | b';' | b',');
                let end = self.next_at_depth_0(at, ends);
                return self.mask[at..end].contains("=>");
            }
            let Some(next) = rest.chars().next() else {
                return false;
            };
            match next {
                ')' | ']' | '}' => comma = false,
                ',' => comma = true,
                '|' | '&' => {}
                // The rest of a pattern after a comma or in an alternative.
                '(' | '[' | '{' => at = self.closing(at),
                '.' | ':' | '@' if at > to => {}
                c if at > to && (c.is_alphanumeric() || c == '_') => {
                    let before = self.mask[..at].trim_end();
                    if before.ends_with([')', ']', '}']) {
                        return false;
                    }
                }
                _ => return false,
            }
            at += next.len_utf8();
        }
    }

    /// Whether every revision that the `format!` opening at `open` writes is certain: each
    /// starts with a full ref, or is made of values [`Self::is_revision`] takes. What
    /// follows a `:` is a path. A range is judged where it is written, not here.
    fn is_revision_text(&self, open: usize) -> bool {
        let Some(literal) = self.arguments(open).into_iter().next() else {
            return false;
        };
        let text = literal.literal.unwrap_or_default();
        is_range(&text) || self.bare_sides(open).is_empty()
    }

    /// The sides of the revision or range that the `format!` opening at `open` writes that
    /// can be a bare branch name.
    fn bare_sides(&self, open: usize) -> Vec<String> {
        let mut values = self.arguments(open).into_iter();
        let text = values.next().and_then(|value| value.literal);
        let Some(text) = text else {
            return vec![String::new()];
        };
        let (named, positional): (Vec<_>, Vec<_>) = values
            .map(|value| {
                let text = &self.mask[value.at.clone()];
                let name = text.split_once('=').map(|(name, _)| name.trim());
                (name.map(str::to_string), value.at)
            })
            .partition(|(name, _)| name.is_some());
        let mut positional = positional.into_iter();
        let mut is_certain = |name: &str| {
            let given = if name.is_empty() {
                positional.next().map(|(_, at)| at)
            } else {
                let given = named.iter().find(|(n, _)| n.as_deref() == Some(name));
                given.map(|(_, at)| at.start + self.mask[at.clone()].find('=').unwrap() + 1..at.end)
            };
            match given {
                Some(at) => self.is_revision(at),
                None => self.is_a_revisions_name(name, open),
            }
        };
        let mut bare = Vec::new();
        for side in sides(&text) {
            let revision = &side[..path_start(&side)];
            let value = option_value(revision).unwrap_or(revision);
            let full = ["refs/heads/", "refs/remotes/", "refs/tags/"]
                .iter()
                .any(|prefix| value.starts_with(prefix));
            // Every placeholder is asked, so that a positional value is not left over.
            let certain: Vec<bool> = placeholders(&side)
                .into_iter()
                .map(|(at, name)| is_certain(name) || at >= revision.len())
                .collect();
            if names_a_branch(value) || !(full || certain.iter().all(|one| *one)) {
                bare.push(side);
            }
        }
        bare
    }

    /// The arguments of `git <verb>` that git reads as a revision. The verb is one that
    /// [`is_classified`] knows.
    fn revision_slots(&self, verb: &str, arguments: &[Argument]) -> Vec<Argument> {
        let is = |argument: &Argument, texts: &[&str]| {
            let text = argument.literal.as_deref();
            text.is_some_and(|text| texts.contains(&text))
        };
        // `-m` takes a value with these alone; `git log -m <revision>` has none.
        let message = matches!(verb, "cherry-pick" | "merge" | "notes" | "revert" | "tag");
        let before_paths = arguments.iter().take_while(|a| !is(a, &["--"]));
        let mut values = Vec::new();
        let mut after_value_option = false;
        for argument in before_paths.clone() {
            let option = argument.literal.as_deref().unwrap_or_default();
            if !std::mem::take(&mut after_value_option) && !option.starts_with('-') {
                values.push(argument.clone());
            }
            after_value_option = option == "--git-path" || (option == "-m" && message);
        }
        let has = |options: &[&str]| before_paths.clone().any(|argument| is(argument, options));
        let has_paths = arguments.iter().any(|argument| is(argument, &["--"]));
        // `&format!("--merged={..}")`.
        let has_built_option = values.iter().any(|value| {
            let text = self.code[value.at.clone()].trim_start_matches('&');
            text.starts_with("format!(\"--")
        });
        let start_after = |names: usize| values.iter().skip(names).cloned().collect();
        match verb {
            "branch" | "tag" if has(FILTERS) || has_built_option => values,
            "branch" if has(&["-d", "-D", "-m", "-M", "--delete"]) => Vec::new(),
            "branch" | "tag" => start_after(1),
            "checkout" | "switch" if has(&["-b", "-B", "-c", "-C"]) => start_after(1),
            "checkout" | "switch" if has_paths || has(&["--detach", "-d"]) => values,
            // `add -b <branch> <path> <start>`, `add --detach <path> <start>`.
            "worktree" if has(&["-b", "-B"]) => start_after(3),
            "worktree" if has(&["--detach", "-d"]) => start_after(2),
            // The plain name of a branch to check out.
            "checkout" | "switch" | "worktree" => Vec::new(),
            verb if REVISION_VERBS.contains(&verb) => values,
            _ => Vec::new(),
        }
    }
}

/// The position of the git verb in `arguments`: the first one that is no global option.
fn verb_position(arguments: &[Argument]) -> Option<usize> {
    let mut at = 0;
    loop {
        let text = arguments.get(at)?.literal.as_deref();
        match GLOBAL_OPTIONS
            .iter()
            .find(|(option, _)| Some(*option) == text)
        {
            Some((_, takes_value)) => at += 1 + usize::from(*takes_value),
            None => return Some(at),
        }
    }
}

/// Whether a list here names the verb `text`.
fn is_git_verb(text: &str) -> bool {
    is_classified(text) || UNSUPPORTED_VERBS.contains(&text)
}

/// Whether the scan knows where the verb `text` takes a revision.
fn is_classified(text: &str) -> bool {
    [REVISION_VERBS, NO_REVISION_VERBS, VERBS_WITH_FORMS]
        .iter()
        .any(|verbs| verbs.contains(&text))
}

/// The value in the option `text`, as in `--merged=<value>`.
fn option_value(text: &str) -> Option<&str> {
    let (_, value) = text.strip_prefix("--")?.split_once('=')?;
    Some(value)
}

/// Whether one side of the literal `text` is the name of the integration or production
/// branch.
fn names_a_branch(text: &str) -> bool {
    text.split("..")
        .map(|side| side.trim_start_matches('.'))
        .map(|side| side.split([':', '~', '^', '@']).next().unwrap_or(side))
        .any(|side| matches!(side, "develop" | "main") || side.starts_with("feature/"))
}

/// The placeholders of the format string `text`, as their positions and names.
fn placeholders(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find('{').map(|open| at + open) {
        if text[open..].starts_with("{{") {
            at = open + 2;
            continue;
        }
        let close = open + text[open..].find('}').expect("a format string");
        let name = text[open + 1..close].split(':').next().unwrap_or_default();
        found.push((open, name));
        at = close + 1;
    }
    found
}

/// Where the path in the revision `text` starts: its first `:` outside a placeholder.
fn path_start(text: &str) -> usize {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ':' if depth == 0 => return at,
            _ => {}
        }
    }
    text.len()
}

/// The sides of the range in the format string `text`, or `text` when it is none.
fn sides(text: &str) -> Vec<String> {
    if is_range(text) {
        text.split("..")
            .map(|side| side.trim_start_matches('.').to_string())
            .collect()
    } else {
        vec![text.to_string()]
    }
}

/// Whether the format string `text` writes a range: one word with `..` in it, next to a
/// placeholder.
fn is_range(text: &str) -> bool {
    let is_joined = |at: usize| {
        let (left, right) = (&text[..at], text[at..].trim_start_matches('.'));
        (left.ends_with('}') && !right.is_empty()) || right.starts_with('{')
    };
    !text.contains(char::is_whitespace) && text.match_indices("..").any(|(at, _)| is_joined(at))
}

/// The bare revision arguments in the production part of `source`: a verb the scan does not
/// know, a revision slot of a git verb, an argument of a [`SINKS`] function or a side of a formatted range that is not
/// traced to a `Revision`, and a listing that shortens ref names, which git prints as
/// `heads/<name>` beside a tag of that name.
fn bare_revisions(source: &str) -> Vec<Finding> {
    let production = Production::new(source);
    let mut bare: Vec<Range<usize>> = Vec::new();
    let mut check = |arguments: Vec<Argument>| {
        bare.extend(
            arguments
                .into_iter()
                .filter(|argument| !production.is_revision(argument.at.clone()))
                .map(|argument| argument.at),
        );
    };
    let lists = production.git_lists();
    let mut unknown = Vec::new();
    for GitList { verb, arguments } in &lists {
        match verb.literal.as_deref().filter(|name| is_classified(name)) {
            Some(name) => check(production.revision_slots(name, arguments)),
            None => unknown.push(verb.at.clone()),
        }
    }
    for (sink, positions) in SINKS {
        for at in production.words(sink, 0..production.mask.len()) {
            let open = at + sink.len();
            let is_call =
                production.mask[open..].starts_with('(') && !production.mask[..at].ends_with("fn ");
            if is_call {
                let arguments = production.arguments(open);
                check(positions.iter().map(|at| arguments[*at].clone()).collect());
            }
        }
    }
    for at in production.words("format!", 0..production.mask.len()) {
        let open = at + "format!".len();
        let literal = production.arguments(open).into_iter().next();
        let text = literal.and_then(|literal| literal.literal);
        if text.is_some_and(|text| is_range(&text)) && !production.bare_sides(open).is_empty() {
            bare.push(at..production.closing(open) + 1);
        }
    }
    bare.extend(unknown);
    for GitList { verb, arguments } in &lists {
        let verb = verb.literal.as_deref().unwrap_or_default();
        let names = |text: &str| option_value(text).is_some_and(names_a_branch);
        let shortens = |text: &str| {
            text.contains("refname:short")
                || text.starts_with("--abbrev-ref")
                || (verb == "symbolic-ref" && text == "--short")
        };
        let short = arguments.iter().filter(|a| {
            a.literal
                .as_deref()
                .is_some_and(|text| shortens(text) || names(text))
        });
        bare.extend(short.map(|argument| argument.at.clone()));
    }
    bare.sort_by_key(|at| at.start);
    bare.dedup();
    bare.iter().map(|at| production.finding(at)).collect()
}

/// The production functions of `source` that read a base name or the phase branch
/// prefix, each with how it uses it: `helper` when it makes a `Revision` or chooses the
/// start of a count, and `name` when it only compares, prints or passes the name on.
fn base_name_readers(source: &str) -> BTreeSet<(String, &'static str)> {
    let production = Production::new(source);
    let mask = &production.mask;
    let mut reads = Vec::new();
    for word in ["develop", "base_branch", "feature_prefix"] {
        reads.extend(
            production
                .words(word, 0..mask.len())
                .into_iter()
                .filter(|at| {
                    let after = mask[at + word.len()..].trim_start();
                    // A field given a value or a type, an assignment, a definition.
                    let is_field = after.starts_with(':') && !after.starts_with("::");
                    let is_set = after.starts_with('=') && !after.starts_with("==");
                    !is_field && !is_set && !mask[..*at].ends_with("fn ")
                }),
        );
        let inline = ["}", ":"].map(|end| format!("{{{word}{end}"));
        for inline in inline {
            let found = production.code.match_indices(&inline);
            reads.extend(found.map(|(at, _)| at));
        }
    }
    reads
        .into_iter()
        .map(|at| production.function(at))
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, range)| {
            let body = &mask[range];
            let qualifies = body.contains("Revision::") || body.contains("measure_start(");
            (name.to_string(), if qualifies { "helper" } else { "name" })
        })
        .collect()
}

/// Arguments in production code that the scan cannot trace to a `Revision` and that are
/// no bare branch name: (file, function, argument, why).
const ALLOWED: &[(&str, &str, &str, &str)] = &[
    (
        "devflow-cli/src/init.rs",
        "ensure_top_of_main_work_tree",
        "what",
        "a `--` option written in the calls below the closure",
    ),
    (
        "devflow-cli/src/init.rs",
        "is_committed_or_target",
        "blob",
        "a blob id that `git ls-files --stage` printed",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "fast_forward_base_ref",
        "new",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "fast_forward_base_ref",
        "expected_old",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "rref",
        "the parameter of the closure `resolve`; a sink, so its calls are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "&local_sha",
        "a commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "&remote_sha",
        "a commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-cli/src/review.rs",
        "reviewer_change",
        "&base",
        "a commit id: `review_base_for`'s answer",
    ),
    (
        "devflow-cli/src/review.rs",
        "reviewer_change",
        "head",
        "a commit id that `git rev-parse HEAD` printed",
    ),
    (
        "devflow-cli/src/review.rs",
        "path_changed",
        "base",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review.rs",
        "path_changed",
        "head",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review.rs",
        "blob_at",
        "object.as_str()",
        "a path at a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review_cover.rs",
        "read_cover_in",
        "newest",
        "a commit id that `git rev-list` printed",
    ),
    (
        "devflow-cli/src/setup.rs",
        "committed_ignore_files",
        "blob",
        "a blob id that `git ls-tree` printed",
    ),
    (
        "devflow-cli/src/staleness.rs",
        "embedded_commit_is_stale",
        "embedded_commit",
        "the commit id build.rs put into the binary",
    ),
    (
        "devflow-cli/src/staleness.rs",
        "ancestry_range_affects_build",
        "embedded_commit",
        "the commit id build.rs put into the binary",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_commit_count_in",
        "pathspec",
        "paths that start with their own `--`",
    ),
    (
        "devflow-core/src/git.rs",
        "range_to",
        "format!(\"{self}..{tip}\")",
        "the helper itself: both sides are a `Revision`",
    ),
    (
        "devflow-core/src/git.rs",
        "resolve_local_branch",
        "&id",
        "the commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-core/src/git.rs",
        "delete_branch",
        "branch",
        "`branch -d` and `-D` take the plain name of a branch",
    ),
    (
        "devflow-core/src/git.rs",
        "rev_count",
        "range",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "r",
        "one of the two parameters below",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "ancestor",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "descendant",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "measure_start",
        "fork",
        "the commit id `start` recorded in the run's state",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "\"--abbrev-ref\"",
        "the checkout's label in the orphan report; git never gets it back",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "format!(\"{base}..HEAD\")",
        "`base` is a parameter; a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "format!(\"{base}..{full}\")",
        "as above; `full` is a full ref that `git for-each-ref` printed",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "&range",
        "one of the two ranges above",
    ),
    (
        "devflow-core/src/worktree.rs",
        "add",
        "start_point",
        "a sink, so its callers are scanned",
    ),
];

/// 56 D-14 (#207), T-56-38: no production code hands git a base or phase branch as a
/// revision, except through `Revision`. Controls, before the real scan: each planted bare
/// name is reported once; the same through the helper, in a comment, in test code, or
/// where git wants a branch's plain name is not. A stale [`ALLOWED`] entry fails too.
#[test]
fn no_production_code_passes_a_bare_branch_as_a_revision() {
    let arguments = |source: &str| -> Vec<String> {
        let found = bare_revisions(source).into_iter();
        found.map(|finding| finding.argument).collect()
    };
    let planted = [
        (
            r#"let range = format!("{}..{branch}", git_flow.develop); git(["log", &range]);"#,
            r#"format!("{}..{branch}", git_flow.develop)"#,
        ),
        (
            r#"let range = format!("{}..{branch}", Revision::local_branch(base));"#,
            r#"format!("{}..{branch}", Revision::local_branch(base))"#,
        ),
        (
            r#"ranges.push(format!("origin/{base}..HEAD"));"#,
            r#"format!("origin/{base}..HEAD")"#,
        ),
        (r#"git(["rev-parse", "--verify", base]);"#, "base"),
        (
            r#"git(["branch", "--format=%(refname:short)"]);"#,
            r#""--format=%(refname:short)""#,
        ),
        (
            r#"git(["branch", "--merged", &self.config.develop]);"#,
            "&self.config.develop",
        ),
        (r#"git(["checkout", "-b", &branch, base]);"#, "base"),
        (
            r#"command.args(["merge-base", "--is-ancestor"]).arg(branch).arg("HEAD");"#,
            "branch",
        ),
        (r#"command.arg("show").arg(branch);"#, "branch"),
        (
            r#"let mut args = vec!["ls-tree", "-r"]; args.push(base); git(&args);"#,
            "base",
        ),
        (
            r#"let tip = format!("{FEATURE_PREFIX}phase-07"); git(["log", &tip]);"#,
            "&tip",
        ),
        (
            r#"let base = Revision::local_branch(base); let base = base.name(); git(["log", &base]);"#,
            "&base",
        ),
        (
            r#"git(["show", &format!("{base}:.planning/ROADMAP.md")]);"#,
            r#"&format!("{base}:.planning/ROADMAP.md")"#,
        ),
        (r#"git(["log", "develop..HEAD"]);"#, r#""develop..HEAD""#),
        (r#"git(["log", DEVELOP]);"#, "DEVELOP"),
        (
            r#"worktree::add(root, &path, &branch, base, true);"#,
            "base",
        ),
        (
            r#"let start = Revision::commit(&git_flow.develop);"#,
            "&git_flow.develop",
        ),
    ];
    for (line, argument) in planted {
        let source = format!("fn planted(base: &str, branch: &str) {{\n    {line}\n}}\n");
        assert_eq!(arguments(&source), [argument], "planted: {line}");
        let commented = format!("fn planted(base: &str) {{\n    // {line}\n}}\n");
        assert_eq!(arguments(&commented), [""; 0], "commented: {line}");
        let in_tests = format!("mod tests {{\n{source}}}\n");
        assert_eq!(arguments(&in_tests), [""; 0], "in tests: {line}");
    }
    for decoy in [
        r#"let base = Revision::local_branch(&git_flow.develop);
           let range = base.range_to(&Revision::local_branch(branch));
           git(["log", &range]); git(["log", &base.range_to(tip)]);"#,
        r#"let range = format!("{}..{tip}", Revision::local_branch(base)); git(["log", &range]);"#,
        r#"git(["rev-parse", "--verify", Revision::local_branch(base).as_str()]);"#,
        r#"git(["show", &format!("{tip}:.planning/ROADMAP.md")]);"#,
        r#"git(["show-ref", "--verify", &format!("refs/heads/{base}")]);"#,
        r#"git(["branch", "--format=%(refname:lstrip=2)"]);"#,
        r#"git(["checkout", base]); git(["branch", "-D", branch]); git(["push", "origin", branch]);"#,
        r#"git(["checkout", "-b", &branch, tip.as_str()]);"#,
        r#"git(["worktree", "add", "-b", branch, &path, tip.as_str()]);"#,
        r#"git(["diff", "--quiet", "HEAD", "--", path]);"#,
        r#"eprintln!("could not fetch `origin {base}`; `origin/{base}` may be old...");"#,
    ] {
        let source = format!("fn decoy(base: &str, tip: &Revision) {{\n    {decoy}\n}}\n");
        assert_eq!(arguments(&source), [""; 0], "decoy: {decoy}");
    }

    let sources = production_sources();
    assert!(sources.len() > 10, "the sources were not found");
    let mut unused: BTreeSet<_> = ALLOWED.iter().collect();
    let mut bare = Vec::new();
    for (file, source) in &sources {
        for found in bare_revisions(source) {
            let allowed = ALLOWED.iter().find(|(path, function, argument, _)| {
                (*path, *function, *argument) == (file, &found.function, &found.argument)
            });
            match allowed {
                Some(entry) => {
                    unused.remove(entry);
                }
                None => bare.push(format!(
                    "crates/{file}:{} in `{}`: {}",
                    found.line, found.function, found.argument
                )),
            }
        }
    }
    assert_eq!(
        bare,
        Vec::<String>::new(),
        "git gets a revision that is not traced to `Revision`; build it with \
         `Revision::local_branch` or `Revision::origin_branch`"
    );
    assert_eq!(unused, BTreeSet::new(), "stale entries in ALLOWED");
    for (file, function, _, reason) in ALLOWED {
        assert!(!reason.is_empty(), "{file} `{function}` needs a reason");
    }
}

/// Every production function that reads the base name or the phase branch prefix, as
/// (file, function, how). `helper` makes a `Revision` of it or has `measure_start` do so;
/// `name` compares it, prints it or passes it on as a plain name.
const READERS: &[(&str, &str, &str)] = &[
    ("devflow-cli/src/commands.rs", "cleanup", "name"),
    ("devflow-cli/src/commands.rs", "discard_base", "name"),
    (
        "devflow-cli/src/commands.rs",
        "discard_base_without_a_run",
        "name",
    ),
    ("devflow-cli/src/commands.rs", "gather_guard_facts", "name"),
    ("devflow-cli/src/commands.rs", "open_branch_entries", "name"),
    (
        "devflow-cli/src/commands.rs",
        "tag_exists_and_reachable",
        "helper",
    ),
    (
        "devflow-cli/src/commands.rs",
        "uses_the_project_base",
        "name",
    ),
    ("devflow-cli/src/init.rs", "decide", "helper"),
    ("devflow-cli/src/init.rs", "settings_with_base", "name"),
    ("devflow-cli/src/pipeline_launch.rs", "advance_with", "name"),
    (
        "devflow-cli/src/pipeline_launch.rs",
        "hand_off_agent",
        "helper",
    ),
    (
        "devflow-cli/src/pipeline_launch/orphan_check.rs",
        "after_code_success",
        "helper",
    ),
    (
        "devflow-cli/src/pipeline_outcomes.rs",
        "record_validate_failure",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "preflight_interactivity_check_with",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "resolve_start_base",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "unattended_launch_check_reporting_to",
        "name",
    ),
    ("devflow-cli/src/review.rs", "review_base_for", "helper"),
    ("devflow-cli/src/setup.rs", "check_base", "helper"),
    (
        "devflow-core/src/agent_result.rs",
        "evaluate_agent_result_inner",
        "helper",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_branch_name",
        "name",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_commit_count",
        "helper",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_source_commit_count",
        "helper",
    ),
    ("devflow-core/src/config.rs", "base_branch_with", "name"),
    ("devflow-core/src/config.rs", "git_flow_for_project", "name"),
    ("devflow-core/src/git.rs", "cleanup_merged_to", "helper"),
    (
        "devflow-core/src/git.rs",
        "commits_not_in_develop",
        "helper",
    ),
    ("devflow-core/src/git.rs", "delete_branch", "name"),
    ("devflow-core/src/git.rs", "feature_start", "helper"),
    ("devflow-core/src/git.rs", "feature_start_at", "name"),
    ("devflow-core/src/git.rs", "feature_start_force", "helper"),
    (
        "devflow-core/src/git.rs",
        "is_merged_into_develop",
        "helper",
    ),
    ("devflow-core/src/git.rs", "list_feature_branches", "helper"),
    (
        "devflow-core/src/git.rs",
        "merge_feature_into_develop",
        "helper",
    ),
    (
        "devflow-core/src/monitor.rs",
        "enumerate_phase_commits",
        "helper",
    ),
];

/// 56 D-14: a new function that reads the base name fails here until it is in
/// [`READERS`]. Controls: a planted reader of each of the three names is reported with its
/// class; a field that is only set, a comment and test code are not.
#[test]
fn every_reader_of_the_base_name_is_classified() {
    let readers = |source: &str| base_name_readers(source).into_iter().collect::<Vec<_>>();
    for (body, class) in [
        ("flow.develop == name", "name"),
        ("state.base_branch.clone()", "name"),
        ("format!(\"{}phase-07\", flow.feature_prefix)", "name"),
        ("format!(\"from `{base_branch}`\")", "name"),
        ("Revision::local_branch(&flow.develop)", "helper"),
        ("measure_start(root, &flow.develop, None, tip)", "helper"),
    ] {
        let source = format!("fn planted() {{\n    {body}\n}}\n");
        assert_eq!(
            readers(&source),
            [("planted".to_string(), class)],
            "planted: {body}"
        );
        let in_tests = format!("mod tests {{\n{source}}}\n");
        assert_eq!(readers(&in_tests), [], "in tests: {body}");
    }
    for decoy in [
        "state.base_branch = Some(base);",
        "GitFlowConfig { develop: base }",
        "// flow.develop",
        "validate_base_branch(name)",
        "println!(\"set `base_branch` in devflow.toml\")",
    ] {
        let source = format!("fn decoy() {{\n    {decoy}\n}}\n");
        assert_eq!(readers(&source), [], "decoy: {decoy}");
    }

    let sources = production_sources();
    let found: BTreeSet<(&str, String, &str)> = sources
        .iter()
        .flat_map(|(file, source)| {
            let readers = base_name_readers(source).into_iter();
            readers.map(|(function, class)| (file.as_str(), function, class))
        })
        .collect();
    let listed: BTreeSet<(&str, String, &str)> = READERS
        .iter()
        .map(|(file, function, class)| (*file, function.to_string(), *class))
        .collect();
    let new: Vec<_> = found.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&found).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "the readers of the base name changed. Check that each new one gives git the name \
         only through `Revision`, then correct READERS.\nnew: {new:?}\ngone: {gone:?}"
    );
}

/// WR-54: the scan fails closed. Each planted form gives a bare name to git in a way that is
/// not in the list above, or has a verb or a binding the scan cannot judge, and is reported.
/// The decoys are the same forms with a `Revision`, or where git takes a plain name.
#[test]
fn the_scan_reports_what_it_does_not_know() {
    let arguments = |line: &str| -> Vec<String> {
        let source = format!(
            "fn planted(base: &str, other: Option<&str>, tip: &Revision) {{\n    {line}\n}}\n"
        );
        let found = bare_revisions(&source).into_iter();
        found.map(|finding| finding.argument).collect()
    };
    let mut missed = Vec::new();
    for (line, argument) in [
        // A verb the scan knows, in a form that takes a revision.
        (r#"git(["checkout", base, "--", ".planning"]);"#, "base"),
        (r#"git(["checkout", "--detach", base]);"#, "base"),
        (r#"git(["switch", "--detach", base]);"#, "base"),
        (
            r#"git(["worktree", "add", "--detach", &path, base]);"#,
            "base",
        ),
        (
            r#"git(["for-each-ref", "--merged", base, "refs/heads"]);"#,
            "base",
        ),
        (
            r#"git(["for-each-ref", &format!("--contains={base}")]);"#,
            r#"&format!("--contains={base}")"#,
        ),
        (
            r#"git(["branch", &format!("--merged={base}")]);"#,
            r#"&format!("--merged={base}")"#,
        ),
        (
            r#"git(["tag", &format!("--no-merged={base}")]);"#,
            r#"&format!("--no-merged={base}")"#,
        ),
        (r#"git(["tag", "--points-at", base]);"#, "base"),
        (
            r#"git(["branch", "--merged=develop"]);"#,
            r#""--merged=develop""#,
        ),
        (r#"git(["cat-file", "-p", base]);"#, "base"),
        (r#"git(["log", "-m", base]);"#, "base"),
        // A verb it does not know.
        (r#"git(["format-patch", base]);"#, r#""format-patch""#),
        (r#"git_read(root, &["cherry", base])?;"#, r#""cherry""#),
        (
            r#"self.git_output(["range-diff", base, "a", "b"]);"#,
            r#""range-diff""#,
        ),
        (
            r#"git_command(root).args(["shortlog", base]);"#,
            r#""shortlog""#,
        ),
        (
            r#"hermetic_command("git", root).arg("read-tree").arg(base);"#,
            r#""read-tree""#,
        ),
        (
            r#"let args = ["diff-index", base]; run(&args);"#,
            r#""diff-index""#,
        ),
        (
            r#"let mut command = git_command(root); command.arg("grep").arg(base);"#,
            r#""grep""#,
        ),
        (r#"git(["a-new-verb", base]);"#, r#""a-new-verb""#),
        (
            r#"git(["--a-new-option", "log", base]);"#,
            r#""--a-new-option""#,
        ),
        (r#"git([verb, base]);"#, "verb"),
        // A name that a pattern binds again, over the `Revision` of the same name.
        (r#"if let Some(tip) = other { git(["log", tip]); }"#, "tip"),
        (r#"for tip in names { git(["log", tip]); }"#, "tip"),
        (r#"for (at, tip) in names { git(["log", tip]); }"#, "tip"),
        (
            r#"let Some(tip) = other else { return }; git(["log", tip]);"#,
            "tip",
        ),
        (r#"let (tip, at) = pair; git(["log", tip]);"#, "tip"),
        (r#"let Pair { tip, .. } = pair; git(["log", tip]);"#, "tip"),
        (
            r#"match other { Some(tip) => git(["log", tip]), None => done() }"#,
            "tip",
        ),
        (
            r#"match other { Some(tip) if tip.len() > 1 => { git(["log", tip]) } _ => done() }"#,
            "tip",
        ),
        (
            r#"match pair { Pair { tip, .. } => git(["log", tip]) }"#,
            "tip",
        ),
        (r#"names.map(|tip| git(["log", tip]));"#, "tip"),
        (r#"names.map(|(at, tip)| git(["log", tip]));"#, "tip"),
    ] {
        let found = arguments(line);
        if found != [argument] {
            missed.push(format!("{line} gave {found:?}"));
        }
    }
    assert_eq!(missed, Vec::<String>::new(), "planted forms not reported");

    let mut wrong = Vec::new();
    for line in [
        r#"git(["checkout", tip.as_str(), "--", path]);"#,
        r#"git(["checkout", "--", path]);"#,
        r#"git(["checkout", base]);"#,
        r#"git(["worktree", "add", &path, base]);"#,
        r#"git(["worktree", "add", "--detach", &path, tip.as_str()]);"#,
        r#"git(["for-each-ref", "--merged", tip.as_str(), "refs/heads"]);"#,
        r#"git(["for-each-ref", &format!("--merged={tip}")]);"#,
        r#"git(["branch", &format!("--merged=refs/heads/{base}")]);"#,
        r#"git(["tag", name]); git(["tag", "-m", message, name, tip.as_str()]);"#,
        r#"git(["commit", "-m", message, "--", path]); git(["push", "origin", base]);"#,
        r#"git_command(root).args(["log", "-1"]).args(["--no-walk", tip.as_str()]);"#,
        // No git at all.
        r#"run(["--user", "stop", unit]); let stage = event["stage"]; ["a", base];"#,
        // The name is used, not bound, before the call that has it.
        r#"for at in list(tip) { git(["log", tip]); }"#,
        r#"if let Some(at) = first(tip) { git(["log", tip]); }"#,
        r#"match at { 1 => first(tip), 2 => { second(tip) } _ => git(["log", tip]) }"#,
        r#"match at { 1 => tip, _ => { git(["log", tip]) } }"#,
        r#"let both = a || b(tip) || c; git(["log", tip]);"#,
        r#"names.map(|at| at == tip); git(["log", tip]);"#,
    ] {
        let found = arguments(line);
        if !found.is_empty() {
            wrong.push(format!("{line} gave {found:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new(), "decoys reported");
}
