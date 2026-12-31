//! What the macros of the Linux kernel do to a function in C, which the parser of the language cannot know.

use std::ops::Range;

/// Annotations between the type and the name. Others are found by their look: see [`annotations`].
const PLAIN: [&str; 14] = [
    "notrace", "asmlinkage", "noinline", "noinstr", "noinline_for_stack", "nokprobe_inline", "fastcall", "noinline_for_tracing", "asmlinkage_protect",
    "notrace_noinline", "noclone", "nonstring", "randomized_struct", "flatten",
];
/// They look like annotations and are types, or the language has them.
const TYPES: [&str; 18] = [
    "__inline", "__inline__", "__const", "__const__", "__volatile__", "__signed__", "__signed", "__extension__", "__restrict", "__typeof__", "__typeof",
    "__attribute__", "__declspec", "__cdecl", "__stdcall", "__builtin_va_list", "__gnuc_va_list", "__asm__",
];
const MODIFIERS: [&str; 9] = ["static", "extern", "inline", "const", "volatile", "register", "__inline", "__inline__", "_Noreturn"];

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `static void __sched notrace __schedule(int mode)`: the parser takes `void __sched` for a variable. The words that it
/// must not see are those before the name of a function at the start of a line, when a type is left without them.
pub fn annotations(text: &[u8]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let start = at;
        words.clear();
        if text[at].is_ascii_alphabetic() || text[at] == b'_' {
            loop {
                let from = at;
                while at < text.len() && word(text[at]) {
                    at += 1;
                }
                if at > from {
                    words.push(from..at);
                }
                while at < text.len() && (text[at].is_ascii_whitespace() || text[at] == b'*') {
                    at += 1;
                }
                if at >= text.len() || !word(text[at]) {
                    break;
                }
            }
            if text.get(at) == Some(&b'(') && words.len() > 2 && !after_macros(&text[..start]) {
                out.extend(among(text, &words[..words.len() - 1]));
            }
        }
        // To the next line.
        at = at.max(start);
        at += text[at..].iter().position(|b| *b == b'\n').map_or(text.len() - at, |i| i + 1);
    }
    out
}

/// Whether the line before has macros that belong to this function: `__success __retval(42)`. The parser understands
/// `__naked void f(void)` after them, and not `void f(void)`.
fn after_macros(before: &[u8]) -> bool {
    let mut before = before.trim_ascii_end();
    // A comment can be between them.
    if before.ends_with(b"*/") {
        before = before[..before.windows(2).rposition(|w| w == b"/*").unwrap_or(0)].trim_ascii_end();
    }
    let line = &before[before.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)..];
    !line.starts_with(b"#") && (line.ends_with(b")") || (line.starts_with(b"__") && !line.ends_with(b";")))
}

fn among(text: &[u8], words: &[Range<usize>]) -> Vec<Range<usize>> {
    let is = |r: &Range<usize>, all: &[&str]| all.iter().any(|w| w.as_bytes() == &text[r.clone()]);
    let looks = |i: usize| {
        let w = &text[words[i].clone()];
        // `__u32`, `__poll_t`, `struct __name`.
        let named = i > 0 && is(&words[i - 1], &["struct", "union", "enum"]);
        w.starts_with(b"__") && !w.ends_with(b"_t") && !w.last().is_some_and(u8::is_ascii_digit) && !is(&words[i], &TYPES) && !named
    };
    let sure: Vec<bool> = words.iter().map(|w| is(w, &PLAIN)).collect();
    let maybe: Vec<bool> = (0..words.len()).map(looks).collect();
    let typed = (0..words.len()).any(|i| !sure[i] && !maybe[i] && !is(&words[i], &MODIFIERS));
    // `static __wsum fold(…)`: without another type, it is the type.
    let typed_by_look = !typed && maybe.iter().any(|m| *m);
    (0..words.len()).filter(|i| if typed { sure[*i] || maybe[*i] } else { typed_by_look && sure[*i] }).map(|i| words[i].clone()).collect()
}

/// `SYSCALL_DEFINE2(openat, int, dfd)` is `int openat(int dfd)` for the parser: what to write at which place, with all
/// other places as they are.
pub fn system_calls(text: &[u8]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    let mut line = 0;
    while line < text.len() {
        let next = line + text[line..].iter().position(|b| *b == b'\n').map_or(text.len() - line, |i| i + 1);
        out.extend(system_call(text, line).unwrap_or_default());
        line = next;
    }
    out
}

fn system_call(text: &[u8], start: usize) -> Option<Vec<(usize, u8)>> {
    let rest = &text[start..];
    let macros = [&b"COMPAT_SYSCALL_DEFINE"[..], b"SYSCALL_DEFINE", b"SYSCALL32_DEFINE", b"COMPAT_SYSCALL32_DEFINE"];
    let len = macros.iter().find(|m| rest.starts_with(m))?.len();
    if !rest.get(len)?.is_ascii_digit() || rest.get(len + 1) != Some(&b'(') {
        return None;
    }
    let mut out: Vec<(usize, u8)> = (start..start + len + 2).map(|i| (i, b' ')).collect();
    b"int".iter().zip(start..).for_each(|(b, i)| out[i - start].1 = *b);
    let (mut depth, mut commas) = (1, 0);
    let mut at = start + len + 2;
    while depth > 0 {
        match text.get(at)? {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 1 => {
                commas += 1;
                // The first one ends the name. Then a type and a name take turns.
                match commas {
                    1 => out.push((at, b'(')),
                    n if n % 2 == 0 => out.push((at, b' ')),
                    _ => {}
                }
            }
            b'{' | b'}' | b';' => return None,
            _ => {}
        }
        at += 1;
    }
    if commas == 0 {
        // `SYSCALL_DEFINE0(fork)` has no place for the second bracket but the one after it.
        if !text.get(at)?.is_ascii_whitespace() {
            return None;
        }
        out.push((at - 1, b'('));
        out.push((at, b')'));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_annotations_and_no_types() {
        let hidden = |s: &str| annotations(s.as_bytes()).into_iter().map(|r| s[r].to_owned()).collect::<Vec<_>>().join(" ");
        for (source, expected) in [
            ("static void __sched notrace __schedule(int mode)\n", "__sched notrace"),
            ("asmlinkage __visible void __sched notrace f(void)\n", "asmlinkage __visible __sched notrace"),
            ("static int __init\nfoo(void)\n", "__init"),
            ("static __wsum fold(int a)\n", ""),
            ("static notrace __wsum fold(int a)\n", "notrace"),
            ("__u32 f(void)\n", ""),
            ("static __poll_t f(int a)\n", ""),
            ("static struct __name *f(int a)\n", ""),
            ("static __always_inline __poll_t f(int a)\n", "__always_inline"),
            ("static inline int f(int a)\n", ""),
            ("\tint __x f(a);\n", ""),
            ("__success __retval(42)\n__naked void f(void)\n", ""),
            ("__failure __msg(\"x\")\n/* why */\n__naked void f(void)\n", ""),
            ("int x;\n/* why */\n__naked void f(void)\n", "__naked"),
            ("#define A (1)\n__naked void f(void)\n", "__naked"),
            ("int __x;\nint g(void)\n", ""),
        ] {
            assert_eq!(hidden(source), expected, "{source}");
        }
    }

    #[test]
    fn reads_system_calls() {
        let read = |s: &str| {
            let mut bytes = s.as_bytes().to_vec();
            system_calls(s.as_bytes()).into_iter().for_each(|(i, b)| bytes[i] = b);
            String::from_utf8(bytes).unwrap().split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(read("SYSCALL_DEFINE2(open, const char __user *, name, int, mode)\n{\n}\n"), "int open( const char __user * name, int mode) { }");
        assert_eq!(read("SYSCALL_DEFINE0(fork)\n{\n}\n"), "int fork(){ }");
        assert_eq!(read("#define SYSCALL_DEFINE1(name, ...) x\n"), "#define SYSCALL_DEFINE1(name, ...) x");
        assert_eq!(read("SYSCALL_DEFINE1(open"), "SYSCALL_DEFINE1(open");
    }
}
