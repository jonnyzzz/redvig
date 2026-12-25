//! The ways to describe a name: a regex, a glob, or the beginnings of its words
//! (specs/cli/symbols.md, § Patterns). All become a regex for `Table::matching`.

use grep_matcher::Matcher;
use grep_regex::RegexMatcher;

use crate::symbols::table::matcher;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Form {
    #[default]
    Regex,
    Glob,
    Camel,
}

pub struct Pattern {
    pub text: String,
    /// What the name itself has to match.
    pub name: RegexMatcher,
    /// What the name with its package and types has to match, too.
    pub qualified: Option<RegexMatcher>,
}

impl Pattern {
    pub fn new(text: String, form: Form, qualified: bool, ignore_case: bool) -> Result<Pattern, String> {
        let compile = |p: &str| matcher(p, ignore_case);
        let (name, qualified) = match form {
            Form::Regex if qualified => (compile("")?, Some(compile(&text)?)),
            Form::Regex => (compile(&text)?, None),
            Form::Camel if qualified || ignore_case => return Err("--camel looks at the name alone and at its case".into()),
            Form::Camel => (compile(&camel(&text)?)?, None),
            // Only a glob with a dot can match what has one.
            Form::Glob if qualified || text.contains('.') => {
                let last = text.rsplit('.').next().unwrap_or_default();
                let last = if last.contains("**") { String::new() } else { glob(last)? };
                (compile(&last)?, Some(compile(&glob(&text)?)?))
            }
            Form::Glob => (compile(&glob(&text)?)?, None),
        };
        Ok(Pattern { text, name, qualified })
    }

    pub fn fits_qualified(&self, name: &[u8]) -> bool {
        self.qualified.as_ref().is_none_or(|q| q.is_match(name).unwrap_or(false))
    }
}

/// A pattern for whole package names.
pub fn package(text: &str, form: Form, ignore_case: bool) -> Result<RegexMatcher, String> {
    matcher(&if form == Form::Glob { glob(text)? } else { text.into() }, ignore_case)
}

/// `*` and `?` stay inside of one part of a name; `**` does not, and `**.` can also be nothing.
fn glob(text: &str) -> Result<String, String> {
    let mut out = String::from("^");
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (part, len) = match c {
            '*' if rest.starts_with("**.") => (r"(?:.*\.)?".into(), 3),
            '*' if rest.starts_with("**/") => ("(?:.*/)?".into(), 3),
            '*' if rest.starts_with("**::") => ("(?:.*::)?".into(), 4),
            '*' if rest.starts_with("**") => (".*".into(), 2),
            '*' => ("[^./:]*".into(), 1),
            '?' => ("[^./:]".into(), 1),
            '[' | ']' | '{' | '}' | '\\' => return Err(format!("a glob of names has only *, **, and ?, not {c}: use a regex")),
            c => (regex_syntax::escape(&c.to_string()), c.len_utf8()),
        };
        out.push_str(&part);
        rest = &rest[len..];
    }
    Ok(out + "$")
}

/// Each capital begins a word: `UsProv` is `User…Provider`, and `wUP` is `wake_up_process`.
/// Words may be left out, but not the first one.
fn camel(text: &str) -> Result<String, String> {
    let mut out = String::from("^");
    for (i, c) in text.chars().enumerate() {
        if !c.is_alphanumeric() && c != '_' && c != '$' {
            return Err(format!("{c} is in no name: --camel takes the beginnings of words, as in UsProv"));
        }
        let any = regex_syntax::escape(&c.to_string());
        if i > 0 && c.is_uppercase() {
            let small: String = c.to_lowercase().collect();
            out.push_str(&format!(".*(?:{any}|[_$]{small})"));
        } else {
            out.push_str(&format!("(?i:{any})"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        for (form, pattern, yes, no) in [
            (Form::Glob, "*Provider", &["UserProvider", "Provider"][..], &["UserProviders", "a.UserProvider"][..]),
            (Form::Glob, "get?s", &["getAs"], &["gets", "getABs"]),
            (Form::Glob, "org.keycloak.**.User*", &["org.keycloak.User", "org.keycloak.a.b.UserX"], &["org.keycloak.a.UserX.id", "org.keycloakx.User", "User"]),
            (Form::Glob, "a.**", &["a.b", "a.b.c"], &["b.a.c"]),
            (Form::Glob, "a.*", &["a.b"], &["a.b.c", "axb"]),
            (Form::Glob, "$x", &["$x"], &["x"]),
            (Form::Camel, "UsProv", &["UserProvider", "UserStorageProvider", "usProvider", "USER_PROVIDER"], &["Userprovider", "MyUserProvider", "User"]),
            (Form::Camel, "wUP", &["wake_up_process", "WakeUpNow_Process"], &["wakeup", "wake_up"]),
            (Form::Camel, "gUBI", &["getUserById"], &["getUserId"]),
            (Form::Regex, "^a.*z$", &["abz"], &["abzy"]),
        ] {
            let p = Pattern::new(pattern.into(), form, false, false).unwrap();
            let is = |n: &str| p.name.is_match(n.rsplit('.').next().unwrap().as_bytes()).unwrap() && p.fits_qualified(n.as_bytes()) && (p.qualified.is_some() || !n.contains('.'));
            yes.iter().for_each(|n| assert!(is(n), "{pattern} is {n}"));
            no.iter().for_each(|n| assert!(!is(n), "{pattern} is not {n}"));
        }
        for (form, pattern) in [(Form::Glob, "a[bc]"), (Form::Glob, "{a,b}"), (Form::Camel, "a.b"), (Form::Regex, "(")] {
            assert!(Pattern::new(pattern.into(), form, false, false).is_err(), "{pattern}");
        }
    }
}
