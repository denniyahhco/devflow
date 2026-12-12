//! Letters for a question gate's options (#512, D-17).
//!
//! A question's options carry the letters `a`, `b`, `c`… in option order, and
//! `devflow gate answer` accepts a letter alongside the option id. An exact option
//! id always wins over a letter. A question with more than 26 options, or with any
//! option id that is a single ASCII letter, offers no letters, so a letter given to
//! it is refused as an unknown option. One renderer, [`option_lines`], prints the
//! mapping wherever options are listed: `gate show`, `status` and the stop-point
//! line in `wait`.

use devflow_core::question::QuestionSpec;

/// The letters `spec`'s options carry, in option order, or `None` when it offers
/// none.
pub(crate) fn letters_for(spec: &QuestionSpec) -> Option<Vec<char>> {
    let collides = spec
        .options
        .iter()
        .any(|option| is_single_letter(&option.id));
    if spec.options.len() > LETTERS.len() || collides {
        return None;
    }
    Some(LETTERS.chars().take(spec.options.len()).collect())
}

/// The letters an option can carry, in order. A question with more options than
/// this offers none.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

/// Whether `id` is one ASCII letter, which an answer could not tell from a letter.
fn is_single_letter(id: &str) -> bool {
    let mut chars = id.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_alphabetic())
}

/// The option id `given` names in `spec`: an exact option id first, then a letter.
/// `None` when it names no option.
pub(crate) fn resolve_choice(spec: &QuestionSpec, given: &str) -> Option<String> {
    if let Some(option) = spec.options.iter().find(|option| option.id == given) {
        return Some(option.id.clone());
    }
    let letters = letters_for(spec)?;
    let mut chars = given.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let place = letters.iter().position(|offered| *offered == letter)?;
    Some(spec.options[place].id.clone())
}

/// One line per option of `spec`, in option order, each string passed through
/// `safe`: `  a) <id>: <label> (recommended)` when letters are offered, and
/// `  <id>: <label>` otherwise.
pub(crate) fn option_lines(spec: &QuestionSpec, safe: &dyn Fn(&str) -> String) -> Vec<String> {
    let letters = letters_for(spec);
    spec.options
        .iter()
        .enumerate()
        .map(|(place, option)| {
            let marker = if spec.recommended.as_deref() == Some(option.id.as_str()) {
                " (recommended)"
            } else {
                ""
            };
            let letter = letters
                .as_ref()
                .map(|letters| format!("{}) ", letters[place]))
                .unwrap_or_default();
            format!(
                "  {letter}{}: {}{marker}",
                safe(&option.id),
                safe(&option.label)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::question::{QuestionKind, QuestionOption};

    /// A question offering `ids`, in that order, each labelled with its id.
    fn spec_of(ids: &[&str]) -> QuestionSpec {
        QuestionSpec {
            question_id: devflow_core::question::new_question_id(),
            question: "Pick one".to_string(),
            options: ids
                .iter()
                .map(|id| QuestionOption {
                    id: (*id).to_string(),
                    label: (*id).to_string(),
                    description: None,
                })
                .collect(),
            context: None,
            kind: QuestionKind::Decision,
            recommended: None,
        }
    }

    /// `count` options named `opt-1`, `opt-2`…
    fn numbered(count: usize) -> QuestionSpec {
        let ids: Vec<String> = (1..=count).map(|n| format!("opt-{n}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        spec_of(&refs)
    }

    #[test]
    fn letters_label_options_in_order() {
        let spec = spec_of(&["amend", "keep", "defer"]);
        assert_eq!(letters_for(&spec), Some(vec!['a', 'b', 'c']));
        assert_eq!(resolve_choice(&spec, "b").as_deref(), Some("keep"));
        assert_eq!(resolve_choice(&spec, "a").as_deref(), Some("amend"));
        assert_eq!(resolve_choice(&spec, "c").as_deref(), Some("defer"));
        // Past the last option, upper case and empty are unknown options.
        assert_eq!(resolve_choice(&spec, "d"), None);
        assert_eq!(resolve_choice(&spec, "B"), None);
        assert_eq!(resolve_choice(&spec, ""), None);
        let lines = option_lines(&spec, &|text| text.to_string());
        assert_eq!(
            lines,
            vec!["  a) amend: amend", "  b) keep: keep", "  c) defer: defer"]
        );
    }

    #[test]
    fn no_letters_when_an_option_id_is_a_single_letter() {
        let spec = spec_of(&["x", "fix"]);
        assert_eq!(letters_for(&spec), None);
        assert_eq!(resolve_choice(&spec, "x").as_deref(), Some("x"));
        // `a` would be `x`'s letter, but none is offered.
        assert_eq!(resolve_choice(&spec, "a"), None);
        assert_eq!(resolve_choice(&spec, "b"), None);
        let lines = option_lines(&spec, &|text| text.to_string());
        assert_eq!(lines, vec!["  x: x", "  fix: fix"]);
    }

    #[test]
    fn no_letters_over_twenty_six_options() {
        assert_eq!(letters_for(&numbered(27)), None);
        assert_eq!(resolve_choice(&numbered(27), "a"), None);
        let all: Vec<char> = ('a'..='z').collect();
        assert_eq!(letters_for(&numbered(26)), Some(all));
        assert_eq!(
            resolve_choice(&numbered(26), "z").as_deref(),
            Some("opt-26")
        );
    }

    #[test]
    fn an_exact_id_wins_over_a_letter() {
        let spec = spec_of(&["keep", "a-plan"]);
        assert_eq!(resolve_choice(&spec, "a-plan").as_deref(), Some("a-plan"));
        assert_eq!(resolve_choice(&spec, "a").as_deref(), Some("keep"));
        assert_eq!(resolve_choice(&spec, "b").as_deref(), Some("a-plan"));
    }
}
