//! Translation of regular expressions to the matcher in `parser.lua`.

use super::lua;
use regex_syntax::ast::{self, Ast};
use regex_syntax::hir::{Class, Hir, HirKind, Look};

/// The Lua code of a pattern, and of the look-ahead at its end if there is one. The error is
/// the construct that is not supported.
pub fn translate(pattern: &str) -> Result<(String, Option<String>), String> {
    if let Ok(p) = regex_syntax::parse(pattern) {
        return Ok((hir(&p)?, None));
    }
    let look_ahead = pattern.match_indices("(?=").find_map(|(i, start)| {
        let ahead = regex_syntax::parse(pattern[i + start.len()..].strip_suffix(')')?).ok()?;
        let before = &pattern[..i];
        // In `a|b(?=c)`, the look-ahead belongs to `b`. Flags such as `(?i)` apply to it too.
        let whole = match &ast::parse::Parser::new().parse(before).ok()? {
            Ast::Alternation(_) | Ast::Flags(_) => false,
            Ast::Concat(c) => !c.asts.iter().any(|a| matches!(a, Ast::Flags(_))),
            _ => true,
        };
        Some((regex_syntax::parse(before).ok().filter(|_| whole)?, ahead))
    });
    match look_ahead {
        Some((before, ahead)) => Ok((hir(&before)?, Some(hir(&ahead)?))),
        None => Err("look-around, back-references and other special constructs".into()),
    }
}

fn hir(h: &Hir) -> Result<String, String> {
    let list = |items: &[Hir]| items.iter().map(hir).collect::<Result<Vec<_>, _>>().map(|l| lua::table(&l));
    Ok(match h.kind() {
        HirKind::Empty => "re.seq({})".to_string(),
        HirKind::Literal(l) => {
            let text = std::str::from_utf8(&l.0).map_err(|_| "patterns for bytes")?;
            let chars: Vec<String> = text.chars().map(|c| class([(c as u32, c as u32)])).collect();
            if let [c] = chars.as_slice() { c.clone() } else { format!("re.seq({})", lua::table(&chars)) }
        }
        HirKind::Class(Class::Unicode(c)) => class(c.ranges().iter().map(|r| (r.start() as u32, r.end() as u32))),
        HirKind::Class(Class::Bytes(_)) => return Err("patterns for bytes".into()),
        HirKind::Look(Look::Start) => "re.at_start".to_string(),
        HirKind::Look(Look::End) => "re.at_end".to_string(),
        HirKind::Look(_) => return Err("the boundaries of words and lines".into()),
        HirKind::Repetition(r) => {
            let max = r.max.map_or("nil".to_string(), |m| m.to_string());
            format!("re.times({}, {}, {max}, {})", hir(&r.sub)?, r.min, !r.greedy)
        }
        HirKind::Capture(c) => hir(&c.sub)?,
        HirKind::Concat(items) => format!("re.seq({})", list(items)?),
        HirKind::Alternation(items) => format!("re.any_of({})", list(items)?),
    })
}

fn class(ranges: impl IntoIterator<Item = (u32, u32)>) -> String {
    let ranges: Vec<String> = ranges.into_iter().map(|(lo, hi)| format!("{lo}, {hi}")).collect();
    format!("re.class({})", lua::table(&ranges))
}

#[cfg(test)]
mod tests {
    use super::translate;

    #[test]
    fn look_ahead_at_the_end() {
        let (pattern, ahead) = translate("a*?(?=b)").unwrap();
        assert_eq!(pattern, "re.times(re.class({ 97, 97 }), 0, nil, true)");
        assert_eq!(ahead.as_deref(), Some("re.class({ 98, 98 })"));
        // Here, the look-ahead does not belong to the whole pattern.
        for p in ["a|b(?=c)", "(?i)a(?=b)", "a(?=b)c", "(a(?=b))", "a(?!b)", r"(a)\1"] {
            assert!(translate(p).is_err(), "{p}");
        }
    }
}
