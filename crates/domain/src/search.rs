//! Text search terms (LIB-03.3, ADR 0020).

use std::fmt;

/// Longest accepted search text, in characters.
pub const MAX_SEARCH_CHARS: usize = 200;
/// Most terms in one search; all must match.
pub const MAX_SEARCH_TERMS: usize = 8;
/// Terms shorter than this cannot use the trigram index and are matched by a
/// scan of the search documents.
pub const MIN_INDEXED_CHARS: usize = 3;

/// A validated search: whitespace-separated terms, each matched as a
/// substring (case- and accent-insensitive) of an asset's file paths, tags,
/// albums, camera, lens or format. Every term must match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTerms(Vec<String>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    Empty,
    TooLong,
    TooManyTerms,
    ControlCharacter,
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "the search text is empty",
            Self::TooLong => "the search text is longer than 200 characters",
            Self::TooManyTerms => "the search text has more than 8 terms",
            Self::ControlCharacter => "the search text contains control characters",
        })
    }
}

impl std::error::Error for SearchError {}

impl SearchTerms {
    pub fn parse(text: &str) -> Result<Self, SearchError> {
        if text.chars().count() > MAX_SEARCH_CHARS {
            return Err(SearchError::TooLong);
        }
        if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
            return Err(SearchError::ControlCharacter);
        }
        let mut terms: Vec<String> = Vec::new();
        for term in text.split_whitespace() {
            if !terms.iter().any(|t| t == term) {
                terms.push(term.to_owned());
            }
        }
        match terms.len() {
            0 => Err(SearchError::Empty),
            n if n > MAX_SEARCH_TERMS => Err(SearchError::TooManyTerms),
            _ => Ok(Self(terms)),
        }
    }

    pub fn terms(&self) -> &[String] {
        &self.0
    }

    /// Terms long enough for the trigram index, as an FTS5 query: each term a
    /// quoted phrase (quotes doubled), all required. `None` if there are none.
    pub fn fts_query(&self) -> Option<String> {
        let phrases: Vec<String> = self
            .0
            .iter()
            .filter(|t| t.chars().count() >= MIN_INDEXED_CHARS)
            .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
            .collect();
        (!phrases.is_empty()).then(|| phrases.join(" "))
    }

    /// Terms too short for the index.
    pub fn short_terms(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(|t| t.chars().count() < MIN_INDEXED_CHARS)
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_split_deduplicated_and_quoted() {
        let s = SearchTerms::parse("  Rome  IMG \"x\" Rome ab ").unwrap();
        assert_eq!(s.terms(), ["Rome", "IMG", "\"x\"", "ab"]);
        // Operators and quotes of FTS5 are literal text inside a phrase.
        assert_eq!(s.fts_query().unwrap(), r#""Rome" "IMG" """x""""#);
        assert_eq!(s.short_terms().collect::<Vec<_>>(), ["ab"]);
        assert_eq!(SearchTerms::parse("ab x").unwrap().fts_query(), None);
        // "OR" is a short term (scanned), "NEAR*" a literal phrase.
        assert_eq!(
            SearchTerms::parse("OR NEAR*").unwrap().fts_query().unwrap(),
            r#""NEAR*""#
        );
    }

    #[test]
    fn invalid_searches_are_refused() {
        assert_eq!(SearchTerms::parse("   "), Err(SearchError::Empty));
        assert_eq!(SearchTerms::parse(&"x".repeat(201)), Err(SearchError::TooLong));
        assert_eq!(SearchTerms::parse("a b c d e f g h i"), Err(SearchError::TooManyTerms));
        assert_eq!(SearchTerms::parse("a\u{0}b"), Err(SearchError::ControlCharacter));
        assert!(SearchTerms::parse("Zürich\t2024").is_ok());
    }
}
