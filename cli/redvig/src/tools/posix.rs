//! POSIX regular expressions, basic and extended with the GNU additions, in
//! Rust regex syntax.

/// Translates one pattern. What Rust regex lacks, such as a backreference,
/// stays as it is and is reported by the regex parser.
pub fn to_rust(pattern: &str, extended: bool) -> String {
    let p: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 8);
    // At the start of an expression, `*` is literal and `^` is an anchor.
    let mut start = true;
    let mut i = 0;
    while i < p.len() {
        let c = p[i];
        i += 1;
        let was_start = std::mem::replace(&mut start, false);
        // `Some`: an operator, whichever way this syntax writes it.
        let operator = match c {
            '\\' if i < p.len() => {
                let next = p[i];
                i += 1;
                if !extended && "(){}|+?".contains(next) {
                    Some(next)
                } else {
                    out.extend(['\\', next]);
                    None
                }
            }
            '(' | ')' | '{' | '}' | '|' | '+' | '?' if extended => Some(c),
            '(' | ')' | '{' | '}' | '|' | '+' | '?' => {
                out.extend(['\\', c]);
                None
            }
            '*' if was_start => {
                out.push_str("\\*");
                None
            }
            '^' if !extended && !was_start => {
                out.push_str("\\^");
                None
            }
            '^' => {
                out.push('^');
                start = true;
                None
            }
            '$' if !extended && !(i == p.len() || (p[i] == '\\' && matches!(p.get(i + 1), Some(')' | '|')))) => {
                out.push_str("\\$");
                None
            }
            '[' => {
                i = bracket(&p, i, &mut out);
                None
            }
            _ => {
                out.push(c);
                None
            }
        };
        match operator {
            Some('{') => match interval(&p, i, extended) {
                Some((text, end)) if !was_start => {
                    out.push_str(&text);
                    i = end;
                }
                _ => out.push_str("\\{"),
            },
            Some('}') => out.push_str("\\}"),
            Some('+' | '?') if was_start => out.extend(['\\', p[i - 1]]),
            Some(op) => {
                out.push(op);
                start = op == '(' || op == '|';
            }
            None => {}
        }
    }
    out
}

/// `n}`, `n,}`, `,m}`, or `n,m}` after an opening brace.
fn interval(p: &[char], start: usize, extended: bool) -> Option<(String, usize)> {
    let close = start + p[start..].iter().position(|c| *c == '}')?;
    let end = if extended { close } else { close.checked_sub(1).filter(|e| *e >= start && p[*e] == '\\')? };
    let body: String = p[start..end].iter().collect();
    let (min, max) = body.split_once(',').map_or((&body[..], None), |(a, b)| (a, Some(b)));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits(min) || !max.is_none_or(digits) || (min.is_empty() && max.is_none_or(str::is_empty)) {
        return None;
    }
    let min = if min.is_empty() { "0" } else { min };
    Some((max.map_or(format!("{{{min}}}"), |max| format!("{{{min},{max}}}")), close + 1))
}

/// A bracket expression, from after the `[`. In POSIX a backslash is an
/// ordinary character there, and Rust's set operators do not exist.
fn bracket(p: &[char], start: usize, out: &mut String) -> usize {
    let mut i = start;
    let mut set = String::from("[");
    if p.get(i) == Some(&'^') {
        set.push('^');
        i += 1;
    }
    let first = i;
    while let Some(&c) = p.get(i) {
        i += 1;
        match c {
            ']' if i - 1 > first => {
                set.push(']');
                out.push_str(&set);
                return i;
            }
            '[' if p.get(i) == Some(&':') => {
                let Some(len) = p[i + 1..].windows(2).position(|w| w == [':', ']']) else {
                    set.push_str("\\[");
                    continue;
                };
                set.push('[');
                set.extend(&p[i..i + len + 3]);
                i += len + 3;
            }
            '\\' if p.get(i).is_some_and(|n| "wWsSdDnt".contains(*n)) => {
                // Not POSIX, but what everyone who writes it means.
                set.extend(['\\', p[i]]);
                i += 1;
            }
            '\\' if p.get(i).is_some_and(|n| "]\\/.-[\"'".contains(*n)) && p[i..].contains(&']') && p[i] != ']' => {
                set.extend(['\\', '\\', '\\', p[i]]);
                i += 1;
            }
            '\\' | '[' | ']' | '&' | '~' => set.extend(['\\', c]),
            '-' if i - 1 == first || p.get(i) == Some(&']') => set.push_str("\\-"),
            _ => set.push(c),
        }
    }
    // Unclosed: the parser reports it.
    out.push('[');
    start
}

#[cfg(test)]
mod tests {
    use super::to_rust;

    #[test]
    fn basic() {
        for (basic, rust) in [
            (r"foo(bar)", r"foo\(bar\)"),
            (r"\(foo\|bar\)\+", "(foo|bar)+"),
            (r"a\{2,3\}", "a{2,3}"),
            (r"a{2}", r"a\{2\}"),
            ("*a", r"\*a"),
            (r"\(*a\)", r"(\*a)"),
            ("a^b$c", r"a\^b\$c"),
            ("^a$", "^a$"),
            (r"\(^a$\)", "(^a$)"),
            (r"\bfoo\b\.c", r"\bfoo\b\.c"),
            ("a+b?", r"a\+b\?"),
            ("a.*b", "a.*b"),
        ] {
            assert_eq!(to_rust(basic, false), rust, "{basic}");
        }
    }

    #[test]
    fn extended() {
        for (ere, rust) in [
            ("(foo|bar)+", "(foo|bar)+"),
            ("a{2}", "a{2}"),
            ("a{,3}", "a{0,3}"),
            ("a{", r"a\{"),
            ("{x}", r"\{x\}"),
            ("[]a]", r"[\]a]"),
            ("[^]a]", r"[^\]a]"),
            ("[[:space:]a]", "[[:space:]a]"),
            ("[a&&b]", r"[a\&\&b]"),
            ("[a[b]", r"[a\[b]"),
            ("[-a]", r"[\-a]"),
            ("[a-]", r"[a\-]"),
            (r"[\w.]", r"[\w.]"),
            (r"[\]", r"[\\]"),
            (r"a\+b", r"a\+b"),
            ("foo$|bar", "foo$|bar"),
        ] {
            assert_eq!(to_rust(ere, true), rust, "{ere}");
            assert!(regex_syntax::parse(&to_rust(ere, true)).is_ok(), "{ere}");
        }
    }
}
