//! Initiators, terminators, separators and scanning for delimited content (spec 12.2, 12.3.2).

use crate::expr_ctx::{self, NodeRef};
use crate::state::{DelimFrame, DelimKind, PResult, PState};
use dfdl_core::Behavior;
use dfdl_core::props::{EncodingErrorPolicy, EscapeKind, GenerateEscape};
use dfdl_io::{BitOrder, BitReader, Charset, Decoded};
use dfdl_ir::literals::{EntityRules, Literal, LiteralPart, is_dfdl_whitespace, parse_literal_list};
use dfdl_ir::markup::DelimList;
use dfdl_ir::text::EscapeScheme;
use dfdl_ir::{FillByte, NoFillByte, Prop, TermCommon, fill_character};

/// How to decode text at the current term.
#[derive(Clone, Copy, Debug)]
pub struct TextCtx {
    pub charset: Charset,
    /// dfdl:utf16Width is 'variable'.
    pub utf16_variable: bool,
    pub bit_order: BitOrder,
    pub ignore_case: bool,
    /// dfdl:fillByte, which fills the alignment of text (unparsing).
    pub fill: FillByte,
    /// dfdl:encodingErrorPolicy is 'replace': a character that the encoding does not have
    /// is written as its replacement character (unparsing).
    pub replace: bool,
    /// Data that is not text in the encoding is an error instead of U+FFFD (parsing).
    pub decoding_errors: bool,
    /// dfdlx:alignmentKind is 'manual': text that is not aligned is an error.
    pub manual_alignment: bool,
}

impl TextCtx {
    /// Moves to the next position where the encoding can have a character (parsing).
    pub fn align(&self, st: &mut PState<'_>) -> PResult<()> {
        self.check_alignment(st).map_err(|m| st.pe(m))?;
        st.align(self.charset.alignment_bits() as u64)
    }

    /// Fills the data up to the next position where the encoding can have a character
    /// (unparsing).
    pub fn write_align(&self, st: &mut PState<'_>, fill: FillByte, what: &str) -> PResult<()> {
        self.check_alignment(st).map_err(|m| st.ue_for(what, m))?;
        st.write_align(self.charset.alignment_bits() as u64, fill, what)
    }

    fn check_alignment(&self, st: &PState<'_>) -> Result<(), String> {
        let bits = self.charset.alignment_bits() as u64;
        if !self.manual_alignment || st.pos.is_multiple_of(bits) {
            return Ok(());
        }
        Err(format!(
            "Text in the encoding {} must be aligned to {bits} bits, but it starts at bit {}, and \
             dfdlx:alignmentKind is 'manual'",
            self.charset.name(),
            st.pos
        ))
    }
}

/// The encoding of a term. Fails with an SDE if the term has none.
fn charset(st: &PState<'_>, c: &TermCommon, current: Option<NodeRef>) -> PResult<Charset> {
    match &c.encoding {
        Some(p) => expr_ctx::prop(st, p, current, &c.description, |v| {
            st.schema.charsets.lookup(&v.to_canonical_string()).ok_or_else(|| format!("Unsupported encoding '{v}'"))
        }),
        None => Err(st.sde(&c.description, "Property encoding is not defined.")),
    }
}

/// dfdl:fillByte of a term.
pub fn fill_byte(st: &PState<'_>, c: &TermCommon, current: Option<NodeRef>) -> PResult<FillByte> {
    match c.fill_byte {
        Err(NoFillByte::EncodingNotKnown(f)) => Ok(fill_character(f, charset(st, c, current)?)),
        f => Ok(f),
    }
}

/// The text context of a term. Fails with an SDE if the term has no encoding.
pub fn text_ctx(st: &PState<'_>, c: &TermCommon, current: Option<NodeRef>) -> PResult<TextCtx> {
    let charset = charset(st, c, current)?;
    Ok(TextCtx {
        charset,
        utf16_variable: c.utf16_variable,
        bit_order: c.bit_order,
        ignore_case: c.markup.ignore_case,
        fill: fill_byte(st, c, current)?,
        replace: c.encoding_error_policy == EncodingErrorPolicy::Replace,
        // With utf16Width 'fixed', surrogates are characters and never errors (spec 11.2.1).
        decoding_errors: c.encoding_error_policy == EncodingErrorPolicy::Error
            && (c.utf16_variable || !matches!(charset, Charset::Utf16Be | Charset::Utf16Le))
            && !st.schema.rules.like_daffodil(Behavior::DecodingErrors),
        manual_alignment: c.manual_alignment,
    })
}

/// Decodes the character at `pos`, if it lies before the current limit. Malformed data
/// decodes as U+FFFD (dfdl:encodingErrorPolicy 'replace').
pub fn char_at(st: &PState<'_>, tc: &TextCtx, pos: u64) -> Option<(char, u64)> {
    if pos >= st.limit {
        return None;
    }
    match tc.charset.decode(&st.input, pos, tc.bit_order) {
        Decoded::Char(c, n) if pos + n as u64 <= st.limit => Some((c, n as u64)),
        Decoded::Malformed(n) if pos + n as u64 <= st.limit => Some(('\u{FFFD}', n as u64)),
        _ => None,
    }
}

/// Decodes the character at `pos` of text that ends at `end` or before, and that becomes
/// part of the infoset or of the match of a pattern. Malformed data is an error if
/// dfdl:encodingErrorPolicy is 'error' (spec 11.2.1), or else U+FFFD.
pub fn content_char(st: &PState<'_>, tc: &TextCtx, pos: u64, end: u64) -> Result<Decoded, String> {
    let input = BitReader::with_bit_len(st.input.data(), end);
    match tc.charset.decode(&input, pos, tc.bit_order) {
        Decoded::Malformed(_) if tc.decoding_errors => Err(format!(
            "The data at bit {pos} is not a character in {}, and encodingErrorPolicy is 'error'",
            tc.charset.name()
        )),
        Decoded::Malformed(n) => Ok(Decoded::Char(char::REPLACEMENT_CHARACTER, n)),
        d => Ok(d),
    }
}

fn same_char(a: char, b: char, ignore_case: bool) -> bool {
    a == b || (ignore_case && a.to_lowercase().eq(b.to_lowercase()))
}

/// Matches one literal at `pos`; returns the end position.
pub fn match_literal(st: &PState<'_>, tc: &TextCtx, lit: &Literal, pos: u64) -> Option<u64> {
    let mut p = pos;
    for part in &lit.parts {
        match part {
            LiteralPart::Char(c) => {
                let (d, n) = char_at(st, tc, p)?;
                if !same_char(*c, d, tc.ignore_case) {
                    return None;
                }
                p += n;
            }
            LiteralPart::Byte(b) => {
                if p + 8 > st.limit {
                    return None;
                }
                let v = st.input.read_code_unit(p, 8, tc.bit_order)?;
                if v as u8 != *b {
                    return None;
                }
                p += 8;
            }
            LiteralPart::Nl => {
                let (d, n) = char_at(st, tc, p)?;
                match d {
                    '\r' => {
                        p += n;
                        if let Some(('\n', m)) = char_at(st, tc, p) {
                            p += m;
                        }
                    }
                    '\n' | '\u{85}' | '\u{2028}' => p += n,
                    _ => return None,
                }
            }
            LiteralPart::Wsp => {
                let (d, n) = char_at(st, tc, p)?;
                if !is_dfdl_whitespace(d) {
                    return None;
                }
                p += n;
            }
            LiteralPart::WspStar | LiteralPart::WspPlus => {
                let mut count = 0;
                while let Some((d, n)) = char_at(st, tc, p) {
                    if !is_dfdl_whitespace(d) {
                        break;
                    }
                    p += n;
                    count += 1;
                }
                if *part == LiteralPart::WspPlus && count == 0 {
                    return None;
                }
            }
        }
    }
    Some(p)
}

/// Matches the longest of a list of literals at the current position. `%ES;` matches
/// with zero length when nothing else does.
pub fn match_longest(st: &PState<'_>, tc: &TextCtx, list: &[Literal], pos: u64) -> Option<(usize, u64)> {
    let mut best: Option<(usize, u64)> = None;
    for (i, l) in list.iter().enumerate() {
        if l.is_es() {
            continue;
        }
        if let Some(end) = match_literal(st, tc, l, pos)
            && best.is_none_or(|(_, b)| end > b)
        {
            best = Some((i, end));
        }
    }
    if best.is_none()
        && let Some(i) = list.iter().position(Literal::is_es)
    {
        return Some((i, pos));
    }
    best
}

/// Evaluates a delimiter property.
pub fn delims(st: &PState<'_>, p: &Prop<DelimList>, current: Option<NodeRef>, what: &str) -> PResult<DelimList> {
    match p {
        Prop::Const(l) => Ok(l.clone()),
        Prop::Expr(e) => {
            let v = expr_ctx::eval(st, e, current, what)?;
            let list =
                parse_literal_list(&v.to_canonical_string(), EntityRules::DELIMITER).map_err(|m| st.sde(what, m))?;
            // Only the literal "" turns delimiters off (spec 12.2, 14.2).
            if list.is_empty() {
                return Err(st.sde(
                    what,
                    format!(
                        "The delimiter expression '{}' returned an empty string, but a non-empty string is required",
                        e.source
                    ),
                ));
            }
            Ok(list)
        }
    }
}

/// The text that dfdl:outputNewLine writes for %NL; (unparsing).
pub fn new_line(st: &PState<'_>, p: &Prop<String>, current: Option<NodeRef>, what: &str) -> PResult<String> {
    match p {
        Prop::Const(s) => Ok(s.clone()),
        Prop::Expr(e) => {
            let v = expr_ctx::eval(st, e, current, what)?;
            dfdl_ir::markup::new_line(&v.to_canonical_string()).map_err(|m| st.sde(what, m))
        }
    }
}

/// Parses required markup (an initiator, terminator or separator). Returns false if it
/// is not present.
pub fn parse_markup(st: &mut PState<'_>, tc: &TextCtx, list: &[Literal]) -> PResult<bool> {
    tc.align(st)?;
    match match_longest(st, tc, list, st.pos) {
        Some((_, end)) => {
            st.pos = end;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// The message for markup that is missing at the current position, as in
/// "Delimiter not found: was looking for the initiator '(' but found 'ab' instead".
pub fn not_found(st: &PState<'_>, tc: &TextCtx, kind: &str, list: &[Literal]) -> String {
    let mut found = String::new();
    let mut pos = st.pos;
    while found.chars().count() < 8
        && let Some((c, n)) = char_at(st, tc, pos)
    {
        found.push(c);
        pos += n;
    }
    let found = if found.is_empty() { "the end of the data".to_string() } else { format!("'{found}'") };
    format!("Delimiter not found: was looking for the {kind} {} but found {found} instead", describe(list))
}

/// Describes a delimiter list for error messages.
pub fn describe(list: &[Literal]) -> String {
    list.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(", ")
}

/// Pushes a frame of in-scope terminating markup.
pub fn push_frame(st: &mut PState<'_>, kind: DelimKind, delims: Vec<Literal>, tc: &TextCtx) {
    st.delims.push(DelimFrame { kind, delims, charset: tc.charset, ignore_case: tc.ignore_case });
}

/// The longest in-scope terminating delimiter that matches at `pos`, and the end of its
/// match.
pub fn longest_delimiter<'a>(st: &'a PState<'_>, tc: &TextCtx, pos: u64) -> Option<(u64, &'a Literal)> {
    st.delims
        .iter()
        .flat_map(|f| {
            let ftc = TextCtx { charset: f.charset, ignore_case: f.ignore_case, ..*tc };
            f.delims
                .iter()
                .filter(|l| !l.can_match_empty())
                .filter_map(move |l| match_literal(st, &ftc, l, pos).map(|end| (end, l)))
        })
        .max_by_key(|(end, _)| *end)
}

/// True if any in-scope terminating delimiter matches at `pos`.
pub fn delimiter_at(st: &PState<'_>, tc: &TextCtx, pos: u64) -> bool {
    st.delims.iter().rev().any(|f| {
        let ftc = TextCtx { charset: f.charset, ignore_case: f.ignore_case, ..*tc };
        f.delims.iter().any(|l| !l.can_match_empty() && match_literal(st, &ftc, l, pos).is_some())
    })
}

/// The result of scanning for delimited content.
pub struct Scan {
    pub text: String,
    /// The end of the content (where the delimiter or the limit was found).
    pub end: u64,
    /// True if scanning stopped at a delimiter rather than at the end of the data.
    pub found_delimiter: bool,
}

/// Scans text from the current position up to the next in-scope delimiter, applying an
/// escape scheme (spec 13.2.1) if one is given. An escape block that has no end is an error.
pub fn scan(
    st: &PState<'_>,
    tc: &TextCtx,
    escape: Option<(&EscapeScheme, Option<char>, Option<char>)>,
) -> Result<Scan, String> {
    let mut text = String::new();
    let mut p = st.pos;
    if let Some((es, ..)) = escape
        && es.kind == EscapeKind::EscapeBlock
        && !es.block_start.is_empty()
        && let Some(end) = match_str(st, tc, &es.block_start, p)
    {
        // Inside an escape block delimiters are not recognized.
        let ee = escape.and_then(|e| e.2);
        let mut q = end;
        let mut inner = String::new();
        loop {
            if let Some(ee) = ee
                && let Some((c, n)) = char_at(st, tc, q)
                && c == ee
                && let Some(after) = match_str(st, tc, &es.block_end, q + n)
            {
                inner.push_str(&es.block_end);
                q = after;
                continue;
            }
            if let Some(after) = match_str(st, tc, &es.block_end, q) {
                text = inner;
                p = after;
                // Content after the block end continues to the next delimiter.
                let rest = scan_plain(st, tc, p, None)?;
                text.push_str(&rest.text);
                return Ok(Scan { text, end: rest.end, found_delimiter: rest.found_delimiter });
            }
            match content_char(st, tc, q, st.limit)? {
                Decoded::Char(c, n) => {
                    inner.push(c);
                    q += n as u64;
                }
                // Delimiters are not recognized before the end of the block, so the content
                // has no end.
                _ => {
                    return Err(format!(
                        "The escape block that starts with '{}' has no end: '{}' was not found",
                        es.block_start, es.block_end
                    ));
                }
            }
        }
    }
    let esc = escape.filter(|e| e.0.kind == EscapeKind::EscapeCharacter).and_then(|(es, ec, ee)| {
        Some(EscapeChars { escape: ec?, escape_escape: ee, only_delimiters: es.only_delimiters() })
    });
    let s = scan_plain(st, tc, p, esc)?;
    text.push_str(&s.text);
    Ok(Scan { text, end: s.end, found_delimiter: s.found_delimiter })
}

/// The characters of an escape scheme with escapeKind 'escapeCharacter'.
struct EscapeChars {
    escape: char,
    escape_escape: Option<char>,
    /// escapeCharacterPolicy 'delimiters': an escape character that is not directly before a
    /// delimiter is part of the text.
    only_delimiters: bool,
}

fn scan_plain(st: &PState<'_>, tc: &TextCtx, mut p: u64, esc: Option<EscapeChars>) -> Result<Scan, String> {
    let mut text = String::new();
    loop {
        if delimiter_at(st, tc, p) {
            return Ok(Scan { text, end: p, found_delimiter: true });
        }
        let Decoded::Char(c, n) = content_char(st, tc, p, st.limit)? else {
            return Ok(Scan { text, end: p, found_delimiter: false });
        };
        let n = n as u64;
        if let Some(e) = &esc {
            if Some(c) == e.escape_escape
                && let Some((c2, n2)) = char_at(st, tc, p + n)
                && c2 == e.escape
            {
                text.push(c2);
                p += n + n2;
                continue;
            }
            if c == e.escape && (!e.only_delimiters || delimiter_at(st, tc, p + n)) {
                match content_char(st, tc, p + n, st.limit)? {
                    Decoded::Char(c2, n2) => {
                        text.push(c2);
                        p += n + n2 as u64;
                    }
                    _ => p += n,
                }
                continue;
            }
        }
        text.push(c);
        p += n;
    }
}

fn match_str(st: &PState<'_>, tc: &TextCtx, s: &str, pos: u64) -> Option<u64> {
    let mut p = pos;
    for c in s.chars() {
        let (d, n) = char_at(st, tc, p)?;
        if !same_char(c, d, tc.ignore_case) {
            return None;
        }
        p += n;
    }
    Some(p)
}

/// True if `text` as a whole matches the literal (used for nil values).
pub fn literal_matches_text(lit: &Literal, text: &str, ignore_case: bool) -> bool {
    fn go(parts: &[LiteralPart], s: &[char], ic: bool) -> bool {
        match parts.split_first() {
            None => s.is_empty(),
            Some((p, rest)) => match p {
                LiteralPart::Char(c) => s.first().is_some_and(|d| same_char(*c, *d, ic)) && go(rest, &s[1..], ic),
                LiteralPart::Byte(b) => s.first().is_some_and(|d| *d as u32 == *b as u32) && go(rest, &s[1..], ic),
                LiteralPart::Nl => {
                    (s.len() >= 2 && s[0] == '\r' && s[1] == '\n' && go(rest, &s[2..], ic))
                        || (s.first().is_some_and(|d| matches!(d, '\r' | '\n' | '\u{85}' | '\u{2028}'))
                            && go(rest, &s[1..], ic))
                }
                LiteralPart::Wsp => s.first().is_some_and(|d| is_dfdl_whitespace(*d)) && go(rest, &s[1..], ic),
                LiteralPart::WspStar | LiteralPart::WspPlus => {
                    let n = s.iter().take_while(|c| is_dfdl_whitespace(**c)).count();
                    let min = if *p == LiteralPart::WspPlus { 1 } else { 0 };
                    (min..=n).rev().any(|k| go(rest, &s[k..], ic))
                }
            },
        }
    }
    if lit.is_es() {
        return text.is_empty();
    }
    let chars: Vec<char> = text.chars().collect();
    go(&lit.parts, &chars, ignore_case)
}

impl TextCtx {
    /// The width of every character in bits, or `None` if it varies. In UTF-16, it varies if
    /// dfdl:utf16Width is 'variable'.
    pub fn fixed_width(&self) -> Option<u32> {
        let varies = self.utf16_variable && matches!(self.charset, Charset::Utf16Be | Charset::Utf16Le);
        if varies { None } else { self.charset.fixed_width() }
    }

    /// The character that is written for `c`: its replacement character if the encoding does
    /// not have `c` and dfdl:encodingErrorPolicy is 'replace' (unparsing).
    pub fn output_char(&self, c: char) -> char {
        match self.charset.replacement() {
            Some(r) if self.replace && self.charset.encoded_bits(c).is_none() => r,
            _ => c,
        }
    }

    /// The number of bits that `c` takes when it is written, or 8 if it cannot be written.
    pub fn output_bits(&self, c: char) -> u64 {
        self.charset.encoded_bits(self.output_char(c)).unwrap_or(8) as u64
    }
}

/// The number of characters that were written since the position `from` (unparsing).
pub fn written_characters(st: &PState<'_>, tc: &TextCtx, from: u64) -> u64 {
    if let Some(width) = tc.fixed_width() {
        return (st.pos - from) / width as u64;
    }
    let out = BitReader::with_bit_len(st.out.as_bytes(), st.pos);
    let (mut n, mut pos) = (0, from);
    loop {
        match tc.charset.decode(&out, pos, tc.bit_order) {
            Decoded::Char(_, bits) | Decoded::Malformed(bits) | Decoded::Truncated(bits) => pos += bits as u64,
            Decoded::End => return n,
        }
        n += 1;
    }
}

/// Writes text in the encoding of `tc` (unparsing).
pub fn write_text(st: &mut PState<'_>, tc: &TextCtx, s: &str, what: &str) -> PResult<()> {
    // Like decoding, an encoding with its own bit order uses it instead of dfdl:bitOrder.
    let bit_order = tc.charset.required_bit_order().unwrap_or(tc.bit_order);
    for c in s.chars() {
        let c = tc.output_char(c);
        let out = &mut st.out;
        if !tc.charset.encode(c, |u, w| out.write_code_unit(u, w, bit_order)) {
            st.pos = st.out.bit_len();
            return Err(st.ue_for(
                what,
                format!("Unable to encode the character '{c}' (U+{:04X}) in {}", c as u32, tc.charset.name()),
            ));
        }
    }
    st.pos = st.out.bit_len();
    Ok(())
}

/// Writes the first delimiter of a list (unparsing, spec 12.2).
pub fn write_delim(st: &mut PState<'_>, tc: &TextCtx, list: &[Literal], new_line: &str, what: &str) -> PResult<()> {
    let Some(lit) = list.first() else { return Ok(()) };
    // Delimiters are text, aligned like the characters of their encoding.
    tc.write_align(st, tc.fill, what)?;
    write_literal(st, tc, lit, new_line, what)
}

/// Writes the characters and the raw bytes (`%#r`) of a literal (unparsing).
pub fn write_literal(st: &mut PState<'_>, tc: &TextCtx, lit: &Literal, new_line: &str, what: &str) -> PResult<()> {
    for part in &lit.parts {
        match part {
            LiteralPart::Byte(b) => {
                st.out.write_code_unit(*b as u32, 8, tc.bit_order);
                st.pos = st.out.bit_len();
            }
            p => {
                let text = Literal { parts: vec![p.clone()] }.unparse_text(new_line);
                write_text(st, tc, &text, what)?;
            }
        }
    }
    Ok(())
}

/// The number of characters of `chars` from `i` on that a literal matches (unparsing).
fn literal_len_at(l: &Literal, chars: &[char], i: usize, ignore_case: bool) -> Option<usize> {
    let ws = |p: usize| chars.get(p).is_some_and(|c| is_dfdl_whitespace(*c));
    let mut p = i;
    for part in &l.parts {
        match part {
            LiteralPart::Char(c) => {
                if !same_char(*c, *chars.get(p)?, ignore_case) {
                    return None;
                }
                p += 1;
            }
            LiteralPart::Byte(b) => {
                if *chars.get(p)? as u32 != *b as u32 {
                    return None;
                }
                p += 1;
            }
            LiteralPart::Nl => match chars.get(p)? {
                '\r' => {
                    p += 1;
                    if chars.get(p) == Some(&'\n') {
                        p += 1;
                    }
                }
                '\n' | '\u{85}' | '\u{2028}' => p += 1,
                _ => return None,
            },
            LiteralPart::Wsp | LiteralPart::WspPlus => {
                if !ws(p) {
                    return None;
                }
                p += 1;
                while *part == LiteralPart::WspPlus && ws(p) {
                    p += 1;
                }
            }
            LiteralPart::WspStar => {
                while ws(p) {
                    p += 1;
                }
            }
        }
    }
    Some(p - i)
}

/// Applies an escape scheme to the text of a delimited element (unparsing, spec 13.2.1).
/// `esc` and `esc_esc` are the escape character and the escape-escape character.
pub fn escape(st: &PState<'_>, text: &str, es: &EscapeScheme, esc: Option<char>, esc_esc: Option<char>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let delimiter_at = |i: usize| {
        st.delims
            .iter()
            .any(|f| f.delims.iter().any(|l| literal_len_at(l, &chars, i, f.ignore_case).is_some_and(|n| n > 0)))
    };
    match es.kind {
        EscapeKind::EscapeCharacter => {
            let Some(ec) = esc else { return text.to_string() };
            let mut out = String::new();
            for (i, &c) in chars.iter().enumerate() {
                if c == ec {
                    out.extend(esc_esc);
                } else if delimiter_at(i) || !es.only_delimiters() && es.extra_escaped.contains(&c) {
                    out.push(ec);
                }
                out.push(c);
            }
            out
        }
        EscapeKind::EscapeBlock => {
            let needed = es.generate == GenerateEscape::Always
                || (0..chars.len()).any(delimiter_at)
                || (!es.block_start.is_empty() && text.starts_with(&es.block_start))
                || (!es.block_end.is_empty() && text.contains(&es.block_end))
                || chars.iter().any(|c| es.extra_escaped.contains(c));
            if !needed {
                return text.to_string();
            }
            let body = match esc_esc {
                Some(eec) if !es.block_end.is_empty() => text.replace(&es.block_end, &format!("{eec}{}", es.block_end)),
                _ => text.to_string(),
            };
            format!("{}{body}{}", es.block_start, es.block_end)
        }
    }
}
