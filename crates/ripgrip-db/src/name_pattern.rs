//! Which schemas or databases the user wants to see.

use serde::{Deserialize, Serialize};

use crate::{Engine, Value, edit::literal};

/// Names with `*` and `?`, such as `app_*, public, -*_old`. Those behind a minus are left out. Without any, it
/// stands for everything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NamePattern(String);

impl NamePattern {
    pub fn new(text: &str) -> Self {
        Self(text.trim().to_owned())
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.parts().next().is_none()
    }

    /// Lower and upper case do not count, as most servers do not tell them apart either.
    pub fn matches(&self, name: &str) -> bool {
        let name: Vec<char> = name.to_lowercase().chars().collect();
        let (left_out, wanted): (Vec<_>, Vec<_>) = self.parts().partition(|(is_left_out, _)| *is_left_out);
        let is_like = |(_, pattern): &(bool, &str)| is_like(&pattern.to_lowercase().chars().collect::<Vec<_>>(), &name);
        (wanted.is_empty() || wanted.iter().any(is_like)) && !left_out.iter().any(is_like)
    }

    /// Makes it stand for one more name.
    pub fn add(&mut self, name: &str) {
        if !self.matches(name) {
            // One that is left out would stay so.
            let kept =
                self.parts().filter(|(is_left_out, pattern)| !is_left_out || !NamePattern::new(pattern).matches(name));
            let kept =
                kept.map(|(is_left_out, pattern)| if is_left_out { format!("-{pattern}") } else { pattern.into() });
            self.0 = kept.collect::<Vec<_>>().join(", ");
        }
        if !self.matches(name) {
            self.0 = if self.0.is_empty() { name.to_owned() } else { format!("{}, {name}", self.0) };
        }
    }

    /// The same for a server, about the column `name`. `None` if every name is fine.
    pub(crate) fn condition(&self, engine: Engine, name: &str) -> Option<String> {
        // Older servers of ClickHouse only know the sign that is the usual one there.
        let (sign, end) = if engine == Engine::ClickHouse { ('\\', "") } else { ('!', " ESCAPE '!'") };
        let like = |(_, pattern): (bool, &str)| {
            let mut like = String::new();
            for letter in pattern.to_lowercase().chars() {
                match letter {
                    '*' => like.push('%'),
                    '?' => like.push('_'),
                    '[' if sign == '\\' => like.push(letter),
                    letter if matches!(letter, '%' | '_' | '[') || letter == sign => like.extend([sign, letter]),
                    letter => like.push(letter),
                }
            }
            format!("LOWER({name}) LIKE {}{end}", literal(engine, &Value::Text(like)))
        };
        let (left_out, wanted): (Vec<_>, Vec<_>) = self.parts().partition(|(is_left_out, _)| *is_left_out);
        let either = |parts: Vec<_>| parts.into_iter().map(like).collect::<Vec<_>>().join(" OR ");
        let wanted = (!wanted.is_empty()).then(|| format!("({})", either(wanted)));
        let left_out = (!left_out.is_empty()).then(|| format!("NOT ({})", either(left_out)));
        let both: Vec<_> = wanted.into_iter().chain(left_out).collect();
        (!both.is_empty()).then(|| both.join(" AND "))
    }

    /// With whether each of them is left out.
    fn parts(&self) -> impl Iterator<Item = (bool, &str)> {
        let parts = self.0.split(',').map(str::trim).map(|part| match part.strip_prefix('-') {
            Some(pattern) => (true, pattern.trim()),
            None => (false, part),
        });
        parts.filter(|(_, pattern)| !pattern.is_empty())
    }
}

fn is_like(pattern: &[char], name: &[char]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        (['*', pattern @ ..], _) => {
            is_like(pattern, name) || matches!(name, [_, rest @ ..] if is_like(&[&['*'], pattern].concat(), rest))
        }
        (['?', pattern @ ..], [_, name @ ..]) => is_like(pattern, name),
        ([letter, pattern @ ..], [first, name @ ..]) => letter == first && is_like(pattern, name),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_stands_for_names() {
        let pattern = NamePattern::new("app_*, Public, -*_old");
        let names = ["app_web", "app_", "public", "APP_WEB", "app_web_old", "billing", "applet"];
        assert_eq!(names.map(|name| pattern.matches(name)), [true, true, true, true, false, false, false]);
        let mut more = pattern.clone();
        more.add("billing");
        more.add("app_web_old");
        assert_eq!(more.text(), "app_*, Public, billing");
        assert_eq!(
            pattern.condition(Engine::Postgres, "name").as_deref(),
            Some(
                "(LOWER(name) LIKE 'app!_%' ESCAPE '!' OR LOWER(name) LIKE 'public' ESCAPE '!') \
                 AND NOT (LOWER(name) LIKE '%!_old' ESCAPE '!')"
            )
        );
    }
}
