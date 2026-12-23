//! Compile the Project filter once per edit, keeping the display path unchanged.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Scope {
    #[default]
    Folder,
    Tree,
    Project,
}

#[derive(Debug)]
enum Field {
    Name,
    Path,
    Category,
    Extension,
    Tag,
}

#[derive(Debug)]
struct Term {
    field: Field,
    value: String,
    exclude: bool,
}

#[derive(Debug, Default)]
pub(super) struct Query {
    pub scope: Scope,
    terms: Vec<Term>,
}

impl Query {
    pub fn parse(raw: &str) -> Self {
        let mut query = Self::default();
        let mut token = String::new();
        let mut quoted = false;
        for ch in raw.chars() {
            match ch {
                '"' => quoted = !quoted,
                _ if ch.is_whitespace() && !quoted => query.push(&mut token),
                _ => token.push(ch),
            }
        }
        query.push(&mut token);
        query
    }

    fn push(&mut self, token: &mut String) {
        let lower = token.trim().to_lowercase();
        token.clear();
        if lower.is_empty() {
            return;
        }
        match lower.as_str() {
            "in:folder" => self.scope = Scope::Folder,
            "in:tree" => self.scope = Scope::Tree,
            "in:project" => self.scope = Scope::Project,
            _ => {
                let exclude = lower.starts_with('-') && lower.len() > 1;
                let text = if exclude { &lower[1..] } else { &lower };
                let (field, value) = match text.split_once(':') {
                    Some(("type", kind)) => (Field::Category, kind),
                    Some(("ext", ext)) => (Field::Extension, ext.trim_start_matches('.')),
                    Some(("path", path)) => (Field::Path, path),
                    Some(("tag", tag)) => (Field::Tag, tag.trim_start_matches('#')),
                    Some(("name", name)) => (Field::Name, name),
                    _ if text.starts_with('#') => (Field::Tag, &text[1..]),
                    _ => (Field::Name, text),
                };
                if !value.is_empty() {
                    self.terms.push(Term {
                        field,
                        value: value.replace('\\', "/"),
                        exclude,
                    });
                }
            }
        }
    }

    /// None rejects the row. Exact names precede prefixes, then infix matches.
    pub fn score(&self, path: &str, category: &str, tags: &[String]) -> Option<usize> {
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let mut score = 0;
        for term in &self.terms {
            let value = term.value.as_str();
            let found = match term.field {
                Field::Name => {
                    if name == value {
                        true
                    } else if name.starts_with(value) {
                        score += 1;
                        true
                    } else {
                        score += 2;
                        name.contains(value)
                    }
                }
                Field::Path => path.contains(value),
                Field::Category => category == value,
                Field::Extension => {
                    category != "folder"
                        && name.rsplit_once('.').is_some_and(|(_, ext)| ext == value)
                }
                Field::Tag => tags.iter().any(|tag| tag == value),
            };
            if found == term.exclude {
                return None;
            }
        }
        Some(score)
    }
}
