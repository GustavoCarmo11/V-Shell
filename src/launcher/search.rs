use std::cell::RefCell;
use std::cmp::Reverse;

use amane::{Apps, DesktopApp, Service};

use super::usage::Usage;

#[derive(Default)]
struct Cache {
    catalog: Vec<DesktopApp>,
    query: String,
    matches: Vec<DesktopApp>,
    refresh: bool,
}

pub(super) fn refresh_order() {
    CACHE.with_borrow_mut(|cache| cache.refresh = true);
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

pub(super) fn with_results<T>(query: &str, use_results: impl FnOnce(&[DesktopApp]) -> T) -> T {
    let query = query.trim().to_lowercase();
    let apps = Apps::read();
    CACHE.with_borrow_mut(|cache| {
        let catalog_changed = cache.catalog != apps.list();
        if cache.refresh || cache.query != query || catalog_changed {
            if catalog_changed {
                cache.catalog = apps.list().to_vec();
            }
            cache.matches = ranked(&cache.catalog, &query, &Usage::read());
            cache.query = query;
            cache.refresh = false;
        }
        drop(apps);
        use_results(&cache.matches)
    })
}

fn ranked(apps: &[DesktopApp], query: &str, usage: &Usage) -> Vec<DesktopApp> {
    let mut matches: Vec<_> = apps
        .iter()
        .filter_map(|app| {
            let rank = if query.is_empty() {
                Rank::default()
            } else {
                score(app.name(), app.description(), query)?
            };
            Some(((rank, Reverse(usage.count(app))), app))
        })
        .collect();
    // Amane's alphabetical order breaks ties.
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, app)| app.clone()).collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Rank {
    description: bool,
    quality: u8,
    cost: usize,
}

fn score(name: &str, description: Option<&str>, query: &str) -> Option<Rank> {
    text_score(&name.to_lowercase(), query).or_else(|| {
        let mut rank = text_score(&description?.to_lowercase(), query)?;
        rank.description = true;
        Some(rank)
    })
}

fn text_score(text: &str, query: &str) -> Option<Rank> {
    if text == query {
        return Some(Rank::default());
    }
    let mut rank = Rank::default();
    for word in query.split_whitespace() {
        let (quality, cost) = word_score(text, word)?;
        rank.quality = rank.quality.max(quality);
        rank.cost += cost;
    }
    Some(rank)
}

fn word_score(text: &str, word: &str) -> Option<(u8, usize)> {
    if text.starts_with(word) {
        return Some((1, text.len()));
    }
    if let Some(rank) = text
        .match_indices(word)
        .map(|(start, _)| {
            let boundary = text[..start]
                .chars()
                .next_back()
                .is_none_or(|ch| !ch.is_alphanumeric());
            (if boundary { 2 } else { 3 }, start)
        })
        .min()
    {
        return Some(rank);
    }

    let first = word.chars().next()?;
    let cost = text
        .match_indices(first)
        .filter_map(|(start, _)| {
            let mut remaining = word.chars().skip(1);
            let mut needed = remaining.next();
            for (offset, ch) in text[start + first.len_utf8()..].chars().enumerate() {
                if Some(ch) == needed {
                    needed = remaining.next();
                    if needed.is_none() {
                        return Some(start + offset);
                    }
                }
            }
            None
        })
        .min()?;
    Some((4, cost))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_prefix_beats_an_internal_match_and_a_match_in_the_description() {
        let spotify = score("Spotify", None, "sp").unwrap();
        let blasphemous = score("Blasphemous", None, "sp").unwrap();
        let description = score("Música", Some("Spotify client"), "sp").unwrap();
        assert!(spotify < blasphemous);
        assert!(blasphemous < description);
    }

    #[test]
    fn finds_characters_in_order_and_supports_multiple_words() {
        assert!(score("Spotify", None, "sptf").is_some());
        assert!(score("Spotify", None, "fst").is_none());
        assert!(score("Visual Studio Code", None, "vis co").is_some());
        assert!(score("Éditeur", None, "édi").is_some());
    }
}
