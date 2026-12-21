use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Where the character (grapheme cluster) after byte `at` ends, or the text's end.
pub fn next_grapheme_boundary(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

/// Where the character (grapheme cluster) before byte `at` starts, or 0.
pub fn previous_grapheme_boundary(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .prev_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// The text's words, and the spaces and punctuation between them, each with where it starts
/// (Unicode's word boundaries, UAX #29).
pub fn word_segments(text: &str) -> impl DoubleEndedIterator<Item = (usize, &str)> {
    text.split_word_bound_indices()
}
