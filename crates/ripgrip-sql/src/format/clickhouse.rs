//! Words of ClickHouse that are keywords only in some places. Everywhere else they are common names of columns.

use crate::TokenKind;

use super::pieces::Piece;

pub(super) fn mark_keywords(pieces: &mut [Piece]) {
    let places: Vec<usize> = (0..pieces.len()).filter(|index| !pieces[*index].is_comment()).collect();
    let words: Vec<&Piece> = places.iter().map(|place| &pieces[*place]).collect();
    let is = |index: usize, list: &[&str]| words.get(index).is_some_and(|piece| piece.is_any(list));
    let follows = |index: usize, list: &[&str]| index > 0 && is(index - 1, list);
    let defines = is(0, &["CREATE", "ATTACH"]);
    let (mut depth, mut item, mut has_fill, mut found) = (0_usize, 0, false, Vec::new());
    for index in 0..words.len() {
        match words[index].text.as_str() {
            "(" => (depth, item) = (depth + 1, index + 1),
            ")" => depth = depth.saturating_sub(1),
            "," => item = index + 1,
            _ => {}
        }
        let is_filling = follows(index, &["WITH"]) && is(index, &["FILL"]);
        has_fill |= is_filling;
        let is_keyword = is_filling
            || is(index, &["ARRAY"]) && is(index + 1, &["JOIN"])
            || is(index, &["TOTALS", "ROLLUP", "CUBE"]) && follows(index, &["WITH"])
            || is(index, &["FUNCTION"]) && follows(index, &["INTO", "TABLE"])
            || is(index, &["CLUSTER"]) && follows(index, &["ON"])
            || has_fill && is(index, &["STEP", "STALENESS", "INTERPOLATE"]) && !follows(index, &[",", "BY"])
            || defines && depth == 0 && is(index, &["ENGINE"]) && is(index + 1, &["="])
            || defines && depth == 0 && is(index, &["TTL", "POPULATE"]) && !follows(index, &["."])
            || defines && depth == 1 && index > item + 1 && is(index, &["ALIAS", "CODEC", "EPHEMERAL", "TTL"])
            || defines
                && depth == 1
                && is(item, &["INDEX"])
                && is(index, &["TYPE", "GRANULARITY"])
                && !is(index + 1, &["TYPE"])
            || defines && depth == 1 && index == item && is(index, &["PROJECTION"]) && is(index + 2, &["("]);
        if is_keyword {
            found.push(places[index]);
        }
    }
    for place in found {
        pieces[place].kind = TokenKind::Keyword;
    }
}
