//! From the scopes that a grammar gives, of which there are thousands, to the few kinds that have a colour.

use std::collections::HashMap;

use syntect::parsing::Scope;

/// What a part of a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Comment,
    Keyword,
    String,
    /// Escapes in a string, and regular expressions.
    Escape,
    /// Numbers, constants, `true`, `self`.
    Constant,
    /// Functions, and the names of attributes and settings.
    Function,
    /// Types, and other names that something is given: sections, headings.
    Type,
    /// The names of tags in markup.
    Tag,
    /// Lines that a diff adds and removes.
    Inserted,
    Deleted,
}

/// Some bytes of a line. Of a line they are in order, and none are in two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// The beginnings of scopes and what they are. Of several the longest counts. Nothing is for what stands in a string and is code again.
const KNOWN: [(&str, Option<Class>); 39] = [
    ("comment", Some(Class::Comment)),
    ("punctuation.definition.comment", Some(Class::Comment)),
    ("string", Some(Class::String)),
    ("punctuation.definition.string", Some(Class::String)),
    ("string.regexp", Some(Class::Escape)),
    ("string.unquoted", None),
    ("string.unquoted.heredoc", Some(Class::String)),
    ("constant", Some(Class::Constant)),
    ("constant.character.escape", Some(Class::Escape)),
    ("support.constant", Some(Class::Constant)),
    ("variable.language", Some(Class::Constant)),
    ("variable.other.constant", Some(Class::Constant)),
    ("keyword", Some(Class::Keyword)),
    ("keyword.operator", None),
    ("keyword.operator.word", Some(Class::Keyword)),
    ("keyword.operator.logical.python", Some(Class::Keyword)),
    ("storage", Some(Class::Keyword)),
    ("entity.name", Some(Class::Type)),
    ("entity.name.tag", Some(Class::Tag)),
    ("entity.name.function", Some(Class::Function)),
    ("entity.other.attribute-name", Some(Class::Function)),
    ("entity.other.inherited-class", Some(Class::Type)),
    ("support.function", Some(Class::Function)),
    ("support.macro", Some(Class::Function)),
    ("variable.function", Some(Class::Function)),
    ("support.type", Some(Class::Type)),
    ("support.type.property-name", Some(Class::Function)),
    ("support.class", Some(Class::Type)),
    ("markup.heading", Some(Class::Type)),
    ("markup.raw", Some(Class::String)),
    ("markup.underline.link", Some(Class::Constant)),
    ("markup.inserted", Some(Class::Inserted)),
    ("markup.deleted", Some(Class::Deleted)),
    ("meta.diff.range", Some(Class::Function)),
    ("meta.diff.header", Some(Class::Type)),
    ("meta.interpolation", None),
    ("meta.template.expression", None),
    ("source", None),
    ("invalid", Some(Class::Deleted)),
];

/// What a scope says of what is in it.
#[derive(Clone, Copy, Debug)]
enum Says {
    Is(Class),
    /// It has no colour, whatever it stands in.
    Plain,
    Nothing,
}

/// What each scope that was met is, so that it is looked for once.
#[derive(Debug, Default)]
pub(crate) struct Classes(HashMap<Scope, Says>);

impl Classes {
    /// What a part is by all the scopes that it is in: the innermost one that says something counts.
    pub(crate) fn of(&mut self, scopes: &[Scope]) -> Option<Class> {
        for &scope in scopes.iter().rev() {
            match *self.0.entry(scope).or_insert_with(|| look(scope)) {
                Says::Is(class) => return Some(class),
                Says::Plain => return None,
                Says::Nothing => {}
            }
        }
        None
    }
}

fn look(scope: Scope) -> Says {
    let name = scope.build_string();
    let fits = |known: &&(&str, Option<Class>)| {
        name.strip_prefix(known.0).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let known = KNOWN.iter().filter(fits).max_by_key(|(known, _)| known.len());
    known.map_or(Says::Nothing, |(_, class)| class.map_or(Says::Plain, Says::Is))
}
