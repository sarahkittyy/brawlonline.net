//! The `search-found` event of a launcher search: the opponent the search found.

use crate::types::{SearchFound, SearchOpponent};
use serde_json::Value;

/// A `search-found` event of a launcher search (docs/design/every-game.md §6), from the social
/// stream or from `GET /v1/me/search` (which tells it again when the stream was down), or `None`
/// when it is not one.
pub fn parse_search_found(ev: &Value) -> Option<SearchFound> {
    let ev = ev.as_object()?;
    let mode = ev.get("mode")?.as_str().filter(|m| *m == "unranked" || *m == "ranked")?;
    let game = ev.get("game")?.as_str().filter(|g| !g.is_empty())?;
    let o = ev.get("opponent")?.as_object()?;
    Some(SearchFound {
        pair: ev.get("pair").and_then(|p| p.as_number().cloned()),
        mode: mode.to_owned(),
        game: game.to_owned(),
        opponent: SearchOpponent {
            uid: o.get("uid")?.as_str()?.to_owned(),
            display_name: o.get("displayName")?.as_str()?.to_owned(),
            connect_code: o.get("connectCode")?.as_str()?.to_owned(),
        },
    })
}
