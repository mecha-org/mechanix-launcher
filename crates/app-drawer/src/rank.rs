//! Ranking of apps for a search: fuzzy on the name, with match positions,
//! then by words of the other terms; and fitting names to a width.

use memchr::memmem::Finder;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub index: usize,
    /// Matched chars of the name; empty when another term matched.
    pub positions: Vec<u32>,
}

/// What a query matches an app on, prepared once, when the apps change,
/// rather than per keystroke.
pub(crate) struct Terms {
    name: Utf32String,
    /// The other terms' words, lowercased, each after a `SEP`, best group
    /// first: tried when the name doesn't match.
    more: String,
    /// Where each group after the first starts in `more`.
    groups: Vec<usize>,
}

/// Before each word in [`Terms::more`]: a query word found right after one
/// starts a word.
const SEP: char = '\0';

impl Terms {
    /// For an app called `name`, also found by `more`, best group first:
    /// the command's name, then `Keywords`, then `GenericName` (GIO's
    /// order).
    pub(crate) fn new<'a>(name: &str, more: impl IntoIterator<Item = Vec<&'a str>>) -> Terms {
        let mut text = String::new();
        let mut groups = Vec::new();
        for (i, group) in more.into_iter().enumerate() {
            if i > 0 {
                groups.push(text.len());
            }
            for word in group.iter().flat_map(|t| words(t)) {
                text.push(SEP);
                text.extend(word.chars().flat_map(char::to_lowercase));
            }
        }
        Terms {
            name: name.into(),
            more: text,
            groups,
        }
    }

    /// The group `at` in `more` falls in.
    fn group(&self, at: usize) -> usize {
        self.groups.partition_point(|&start| start <= at)
    }

    /// How well the query's words match the other terms, as GIO matches the
    /// keys past the name: by the best group each word is in, then whether
    /// it starts a word there or is only inside one; the worst word counts.
    /// `None` when a word is missing.
    fn other_match(&self, query: &[QueryWord]) -> Option<(usize, u8)> {
        let text = self.more.as_bytes();
        query.iter().try_fold((0, 0), |worst, q| {
            let inside = self.group(q.word.find(text)?);
            let starting = q.starting.find(text).map(|at| self.group(at));
            let m = match starting {
                Some(group) if group <= inside => (group, 0),
                _ => (inside, 1),
            };
            Some(worst.max(m))
        })
    }
}

/// A query word, lowercased, and as found at the start of a word: searchers
/// built once per query, for every app.
struct QueryWord {
    word: Finder<'static>,
    starting: Finder<'static>,
}

impl QueryWord {
    fn new(word: &str) -> QueryWord {
        let word: String = word.chars().flat_map(char::to_lowercase).collect();
        QueryWord {
            starting: Finder::new(&format!("{SEP}{word}")).into_owned(),
            word: Finder::new(&word).into_owned(),
        }
    }
}

/// The words of `text`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

pub(crate) struct Ranker {
    matcher: Matcher,
}

impl Ranker {
    pub(crate) fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
        }
    }

    /// Apps whose name matches `query` first, best first, then those only
    /// another term matches, group by group, prefix matches before
    /// substring ones. `apps` arrive A-Z; a stable sort keeps that order
    /// for ties.
    pub(crate) fn rank(&mut self, apps: &[Terms], query: &str) -> Vec<Hit> {
        if query.trim().is_empty() {
            return (0..apps.len())
                .map(|index| Hit {
                    index,
                    positions: Vec::new(),
                })
                .collect();
        }
        let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
        let query_words: Vec<QueryWord> = words(query).map(QueryWord::new).collect();
        // (group, score): group 0 is the name, by its fuzzy score; then each
        // of the other groups, by how well its words match.
        let mut scored: Vec<((usize, u32), Hit)> = Vec::new();
        for (index, app) in apps.iter().enumerate() {
            let mut positions = Vec::new();
            let name = app.name.slice(..);
            if let Some(score) = pattern.indices(name, &mut self.matcher, &mut positions) {
                positions.sort_unstable();
                positions.dedup();
                scored.push(((0, score), Hit { index, positions }));
                continue;
            }
            if query_words.is_empty() {
                continue;
            }
            // Better matches score higher, as names do.
            let other = app
                .other_match(&query_words)
                .map(|(group, m)| (group + 1, u32::from(1 - m)));
            if let Some(rank) = other {
                let positions = Vec::new();
                scored.push((rank, Hit { index, positions }));
            }
        }
        scored.sort_by_key(|&((group, score), _)| (group, std::cmp::Reverse(score)));
        scored.into_iter().map(|(_, hit)| hit).collect()
    }
}

/// Shortens `name` to at most `max_chars` chars, ending in `…` when cut.
pub(crate) fn fit(name: &str, positions: &[u32], max_chars: usize) -> (String, Vec<u32>) {
    if name.chars().count() <= max_chars {
        return (name.to_string(), positions.to_vec());
    }
    if max_chars == 0 {
        return (String::new(), Vec::new());
    }
    let keep = max_chars - 1;
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    let kept = positions
        .iter()
        .copied()
        .filter(|&p| (p as usize) < keep)
        .collect();
    (out, kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx(hits: &[Hit]) -> Vec<usize> {
        hits.iter().map(|h| h.index).collect()
    }

    /// Apps with names only.
    fn names(names: &[&str]) -> Vec<Terms> {
        names.iter().map(|name| Terms::new(name, [])).collect()
    }

    #[test]
    fn prefix_match_ranks_first_with_positions() {
        let hits = Ranker::new().rank(&names(&["Camera", "Chromium", "Clock"]), "chr");
        assert_eq!(hits[0].index, 1);
        assert_eq!(hits[0].positions, vec![0, 1, 2]);
    }

    #[test]
    fn equal_scores_keep_input_order() {
        let hits = Ranker::new().rank(&names(&["Abc", "Xbc"]), "bc");
        assert_eq!(idx(&hits), vec![0, 1]);
    }

    #[test]
    fn non_matches_dropped_and_blank_returns_all() {
        let apps = names(&["Camera", "Chromium", "Clock"]);
        let mut r = Ranker::new();
        assert!(r.rank(&apps, "zzz").is_empty());
        let all = r.rank(&apps, "  ");
        assert_eq!(idx(&all), vec![0, 1, 2]);
        assert!(all.iter().all(|h| h.positions.is_empty()));
    }

    #[test]
    fn positions_are_char_indices() {
        let hits = Ranker::new().rank(&names(&["Café Ölmühle"]), "olm");
        assert_eq!(hits[0].positions, vec![5, 6, 7]);
    }

    #[test]
    fn other_terms_rank_after_names_group_by_group() {
        let apps = [
            Terms::new(
                "Files",
                [
                    vec!["nautilus"],
                    vec!["folder", "browser"],
                    vec!["File Manager"],
                ],
            ),
            Terms::new(
                "Firefox",
                [vec!["firefox"], vec!["internet"], vec!["Web Browser"]],
            ),
            Terms::new("Browser Tools", []),
        ];
        let hits = Ranker::new().rank(&apps, "browser");
        // The name match first, then a keyword, then a generic name.
        assert_eq!(idx(&hits), vec![2, 0, 1]);
        // Every query word has to match.
        assert_eq!(idx(&Ranker::new().rank(&apps, "web brow")), vec![1]);
        assert!(Ranker::new().rank(&apps, "web folder").is_empty());
        assert!(hits[1].positions.is_empty());
        assert_eq!(idx(&Ranker::new().rank(&apps, "nautilus")), vec![0]);
    }

    #[test]
    fn a_word_starting_a_term_ranks_above_one_inside() {
        let apps = [
            Terms::new("Alpha", [vec!["xmanager"]]),
            Terms::new("Beta", [vec!["manager"]]),
        ];
        assert_eq!(idx(&Ranker::new().rank(&apps, "manag")), vec![1, 0]);
    }

    #[test]
    fn fit_truncates_with_ellipsis() {
        let (s, p) = fit("Chromium Web Browser", &[0, 13], 10);
        assert_eq!(s, "Chromium …");
        assert_eq!(p, vec![0]);
    }

    #[test]
    fn fit_short_unchanged_and_zero_empty() {
        assert_eq!(fit("Clock", &[0], 10), ("Clock".to_string(), vec![0]));
        assert_eq!(fit("Clock", &[0], 0), (String::new(), vec![]));
    }
}
