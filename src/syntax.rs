// Written for tig-rs by qq88976321, 2026-12-27.
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! Syntax highlighting of the lines in a diff, for `syntax-highlight = yes`.
//!
//! A small lexer finds keywords, types, strings, numbers and comments.  It only sees the lines
//! that the diff shows, so a comment or string that starts above a chunk is not recognized.
//! To limit the effect of such mistakes, only what is unlikely to be misread can span lines:
//! block comments, triple quotes and the like, but not ordinary quotes.

use crate::line::*;
use crate::view::BoxCell;
use std::ops::Range;

/// A piece of a line and the line type (`LINE_SYNTAX_*`) of its color.  Text between the tokens
/// is plain.
type Token = (Range<usize>, LineType);

#[derive(Debug, PartialEq, Eq)]
struct Quote {
    open: &'static [u8],
    close: &'static [u8],
    has_escapes: bool,
    spans_lines: bool,
}

const fn quote(delimiter: &'static [u8]) -> Quote {
    Quote { open: delimiter, close: delimiter, has_escapes: true, spans_lines: false }
}

const fn multiline_quote(delimiter: &'static [u8]) -> Quote {
    Quote { open: delimiter, close: delimiter, has_escapes: true, spans_lines: true }
}

const fn raw_multiline_quote(open: &'static [u8], close: &'static [u8]) -> Quote {
    Quote { open, close, has_escapes: false, spans_lines: true }
}

#[derive(Debug, PartialEq, Eq)]
struct Language {
    /// File name extensions, or whole names of files.
    files: &'static [&'static [u8]],
    line_comment: &'static [u8],
    /// Whether a line comment only starts at the start of a word, as in `$#` of a shell.
    comment_starts_word: bool,
    /// Whether there are `/* */` comments.
    block_comments: bool,
    nested_comments: bool,
    /// A delimiter comes before those that it starts with.
    quotes: &'static [Quote],
    /// Whether `'` is for characters and also starts lifetimes.
    lifetimes: bool,
    /// Whether a quote directly behind a word is part of it, as in plain text.
    quotes_in_words: bool,
    /// Bytes that can be part of a word, besides letters, digits and `_`.
    word_bytes: &'static [u8],
    preprocessor: bool,
    /// Whether names of types start with a capital letter.
    capitalized_types: bool,
    /// Sorted.
    keywords: &'static [&'static [u8]],
    /// Sorted.
    types: &'static [&'static [u8]],
}

const PLAIN: Language = Language {
    files: &[],
    line_comment: b"",
    comment_starts_word: false,
    block_comments: false,
    nested_comments: false,
    quotes: &[quote(b"\""), quote(b"'")],
    lifetimes: false,
    quotes_in_words: false,
    word_bytes: b"",
    preprocessor: false,
    capitalized_types: false,
    keywords: &[],
    types: &[],
};

const C_LIKE: Language = Language { line_comment: b"//", block_comments: true, capitalized_types: true, ..PLAIN };

static LANGUAGES: [Language; 13] = [
    Language {
        files: &[b"rs"],
        nested_comments: true,
        quotes: &[
            raw_multiline_quote(b"r##\"", b"\"##"),
            raw_multiline_quote(b"r#\"", b"\"#"),
            raw_multiline_quote(b"r\"", b"\""),
            quote(b"\""),
        ],
        lifetimes: true,
        keywords: &[
            b"Self", b"as", b"async", b"await", b"break", b"const", b"continue", b"crate", b"dyn", b"else", b"enum", b"extern", b"false",
            b"fn", b"for", b"if", b"impl", b"in", b"let", b"loop", b"match", b"mod", b"move", b"mut", b"pub", b"ref", b"return", b"self",
            b"static", b"struct", b"super", b"trait", b"true", b"type", b"unsafe", b"use", b"where", b"while",
        ],
        types: &[
            b"bool", b"char", b"f32", b"f64", b"i128", b"i16", b"i32", b"i64", b"i8", b"isize", b"str", b"u128", b"u16", b"u32", b"u64",
            b"u8", b"usize",
        ],
        ..C_LIKE
    },
    Language {
        files: &[b"c", b"cc", b"cpp", b"cxx", b"h", b"hh", b"hpp", b"hxx", b"inl"],
        quotes: &[raw_multiline_quote(b"R\"(", b")\""), quote(b"\""), quote(b"'")],
        preprocessor: true,
        keywords: &[
            b"NULL", b"alignas", b"alignof", b"break", b"case", b"catch", b"class", b"co_await", b"co_return", b"co_yield", b"const",
            b"const_cast", b"constexpr", b"continue", b"decltype", b"default", b"delete", b"do", b"dynamic_cast", b"else", b"enum",
            b"explicit", b"extern", b"false", b"final", b"for", b"friend", b"goto", b"if", b"inline", b"mutable", b"namespace", b"new",
            b"noexcept", b"nullptr", b"operator", b"override", b"private", b"protected", b"public", b"register", b"reinterpret_cast",
            b"restrict", b"return", b"sizeof", b"static", b"static_assert", b"static_cast", b"struct", b"switch", b"template", b"this",
            b"throw", b"true", b"try", b"typedef", b"typename", b"union", b"using", b"virtual", b"volatile", b"while",
        ],
        types: &[
            b"auto", b"bool", b"char", b"double", b"float", b"int", b"int16_t", b"int32_t", b"int64_t", b"int8_t", b"long", b"ptrdiff_t",
            b"short", b"signed", b"size_t", b"ssize_t", b"uint16_t", b"uint32_t", b"uint64_t", b"uint8_t", b"unsigned", b"void",
            b"wchar_t",
        ],
        ..C_LIKE
    },
    Language {
        files: &[b"py", b"pyi", b"pyw"],
        line_comment: b"#",
        quotes: &[multiline_quote(b"\"\"\""), multiline_quote(b"'''"), quote(b"\""), quote(b"'")],
        capitalized_types: true,
        keywords: &[
            b"False", b"None", b"True", b"and", b"as", b"assert", b"async", b"await", b"break", b"class", b"continue", b"def", b"del",
            b"elif", b"else", b"except", b"finally", b"for", b"from", b"global", b"if", b"import", b"in", b"is", b"lambda", b"nonlocal",
            b"not", b"or", b"pass", b"raise", b"return", b"self", b"try", b"while", b"with", b"yield",
        ],
        types: &[b"bool", b"bytes", b"dict", b"float", b"int", b"list", b"object", b"set", b"str", b"tuple"],
        ..PLAIN
    },
    Language {
        files: &[b"cjs", b"cts", b"js", b"jsx", b"mjs", b"mts", b"ts", b"tsx"],
        quotes: &[multiline_quote(b"`"), quote(b"\""), quote(b"'")],
        word_bytes: b"$",
        keywords: &[
            b"abstract", b"as", b"async", b"await", b"break", b"case", b"catch", b"class", b"const", b"continue", b"debugger", b"declare",
            b"default", b"delete", b"do", b"else", b"enum", b"export", b"extends", b"false", b"finally", b"for", b"from", b"function",
            b"if", b"implements", b"import", b"in", b"instanceof", b"interface", b"keyof", b"let", b"namespace", b"new", b"null", b"of",
            b"private", b"protected", b"public", b"readonly", b"return", b"satisfies", b"static", b"super", b"switch", b"this", b"throw",
            b"true", b"try", b"type", b"typeof", b"undefined", b"var", b"while", b"yield",
        ],
        types: &[b"any", b"bigint", b"boolean", b"never", b"number", b"string", b"symbol", b"unknown", b"void"],
        ..C_LIKE
    },
    Language {
        files: &[b"go"],
        quotes: &[raw_multiline_quote(b"`", b"`"), quote(b"\""), quote(b"'")],
        keywords: &[
            b"break", b"case", b"chan", b"const", b"continue", b"default", b"defer", b"else", b"fallthrough", b"false", b"for", b"func",
            b"go", b"goto", b"if", b"import", b"interface", b"iota", b"map", b"nil", b"package", b"range", b"return", b"select",
            b"struct", b"switch", b"true", b"type", b"var",
        ],
        types: &[
            b"any", b"bool", b"byte", b"complex128", b"complex64", b"error", b"float32", b"float64", b"int", b"int16", b"int32", b"int64",
            b"int8", b"rune", b"string", b"uint", b"uint16", b"uint32", b"uint64", b"uint8", b"uintptr",
        ],
        ..C_LIKE
    },
    Language {
        files: &[b"java"],
        quotes: &[multiline_quote(b"\"\"\""), quote(b"\""), quote(b"'")],
        keywords: &[
            b"abstract", b"assert", b"break", b"case", b"catch", b"class", b"continue", b"default", b"do", b"else", b"enum", b"extends",
            b"false", b"final", b"finally", b"for", b"if", b"implements", b"import", b"instanceof", b"interface", b"native", b"new",
            b"null", b"package", b"private", b"protected", b"public", b"record", b"return", b"static", b"super", b"switch",
            b"synchronized", b"this", b"throw", b"throws", b"transient", b"true", b"try", b"var", b"volatile", b"while", b"yield",
        ],
        types: &[b"boolean", b"byte", b"char", b"double", b"float", b"int", b"long", b"short", b"void"],
        ..C_LIKE
    },
    Language {
        files: &[b".bash_profile", b".bashrc", b".profile", b".zshrc", b"bash", b"ksh", b"sh", b"zsh"],
        line_comment: b"#",
        comment_starts_word: true,
        quotes: &[quote(b"\""), Quote { has_escapes: false, ..quote(b"'") }],
        word_bytes: b"$-",
        keywords: &[
            b"break", b"case", b"continue", b"do", b"done", b"elif", b"else", b"esac", b"eval", b"exec", b"exit", b"export", b"fi", b"for",
            b"function", b"if", b"in", b"local", b"readonly", b"return", b"select", b"set", b"shift", b"source", b"then", b"trap",
            b"unset", b"until", b"while",
        ],
        ..PLAIN
    },
    Language {
        files: &[b"Gemfile", b"Rakefile", b"gemspec", b"rake", b"rb"],
        line_comment: b"#",
        comment_starts_word: true,
        capitalized_types: true,
        word_bytes: b"@$?",
        keywords: &[
            b"alias", b"and", b"begin", b"break", b"case", b"class", b"def", b"defined?", b"do", b"else", b"elsif", b"end", b"ensure",
            b"false", b"for", b"if", b"in", b"module", b"next", b"nil", b"not", b"or", b"redo", b"require", b"require_relative", b"rescue",
            b"retry", b"return", b"self", b"super", b"then", b"true", b"undef", b"unless", b"until", b"when", b"while", b"yield",
        ],
        ..PLAIN
    },
    Language { files: &[b"json", b"jsonc"], quotes: &[quote(b"\"")], keywords: &[b"false", b"null", b"true"], capitalized_types: false, ..C_LIKE },
    Language {
        files: &[b"yaml", b"yml"],
        line_comment: b"#",
        comment_starts_word: true,
        quotes_in_words: true,
        word_bytes: b"-./",
        keywords: &[b"false", b"no", b"null", b"true", b"yes"],
        ..PLAIN
    },
    Language {
        files: &[b"Cargo.lock", b"toml"],
        line_comment: b"#",
        quotes: &[
            multiline_quote(b"\"\"\""),
            raw_multiline_quote(b"'''", b"'''"),
            quote(b"\""),
            Quote { has_escapes: false, ..quote(b"'") },
        ],
        word_bytes: b"-",
        keywords: &[b"false", b"true"],
        ..PLAIN
    },
    Language {
        files: &[b"GNUmakefile", b"Makefile", b"makefile", b"mk"],
        line_comment: b"#",
        comment_starts_word: true,
        quotes_in_words: true,
        word_bytes: b"-",
        keywords: &[b"define", b"else", b"endef", b"endif", b"export", b"ifdef", b"ifeq", b"ifndef", b"ifneq", b"include", b"override"],
        ..PLAIN
    },
    Language {
        files: &[b"Containerfile", b"Dockerfile", b"dockerfile"],
        line_comment: b"#",
        comment_starts_word: true,
        quotes_in_words: true,
        word_bytes: b"-",
        keywords: &[
            b"ADD", b"ARG", b"AS", b"CMD", b"COPY", b"ENTRYPOINT", b"ENV", b"EXPOSE", b"FROM", b"HEALTHCHECK", b"LABEL", b"ONBUILD",
            b"RUN", b"SHELL", b"STOPSIGNAL", b"USER", b"VOLUME", b"WORKDIR",
        ],
        ..PLAIN
    },
];

/// The language of the file that a `---` or `+++` line of a diff names.
fn find_language(path: &[u8]) -> Option<&'static Language> {
    /* Git quotes unusual names and puts a tab behind names with spaces. */
    let path = path.strip_suffix(b"\t").unwrap_or(path);
    let path = path.strip_suffix(b"\"").unwrap_or(path);
    let name = path.rsplit(|&c| c == b'/').next()?;
    let extension = name.iter().rposition(|&c| c == b'.').map(|dot| &name[dot + 1..]);

    LANGUAGES.iter().find(|language| language.files.iter().any(|file| *file == name || Some(*file) == extension))
}

/// What a line starts in, because of the lines before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Context {
    #[default]
    Code,
    Comment {
        depth: u32,
    },
    Quoted(&'static Quote),
}

fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

fn utf8_char_length(first: u8) -> usize {
    match first {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

/// Finds the tokens of one line.
struct Lexer<'a> {
    language: &'static Language,
    text: &'a [u8],
    pos: usize,
    tokens: &'a mut Vec<Token>,
}

impl Lexer<'_> {
    fn rest(&self) -> &[u8] {
        &self.text[self.pos..]
    }

    fn add_token(&mut self, start: usize, type_: LineType) {
        self.tokens.push((start..self.pos, type_));
    }

    /// Tokenize the line and return what the next one starts in.
    fn run(mut self, context: Context) -> Context {
        let mut context = match context {
            Context::Code => self.start_of_line(),
            Context::Comment { depth } => self.comment(0, depth),
            Context::Quoted(quote) => self.quoted(0, quote),
        };

        while self.pos < self.text.len() {
            context = self.code();
        }
        context
    }

    fn start_of_line(&mut self) -> Context {
        let Some(indent) = self.text.iter().position(|c| !c.is_ascii_whitespace()) else {
            self.pos = self.text.len();
            return Context::Code;
        };

        self.pos = indent;
        /* A line like this one is most likely in a comment that starts above the chunk. */
        if self.language.block_comments && self.rest().starts_with(b"*") && matches!(self.rest().get(1), None | Some(b' ' | b'/' | b'\t')) {
            self.comment(indent, 1);
        } else if self.language.preprocessor && self.rest().starts_with(b"#") {
            self.pos += 1;
            self.skip_while(|c| c == b' ' || c == b'\t');
            self.skip_while(is_word_byte);
            self.add_token(indent, LINE_SYNTAX_KEYWORD);
        }
        Context::Code
    }

    fn skip_while(&mut self, matches: impl Fn(u8) -> bool) {
        self.pos += self.rest().iter().take_while(|&&c| matches(c)).count();
    }

    /// Go on to the end of the comment of which the token started at `start`.
    fn comment(&mut self, start: usize, mut depth: u32) -> Context {
        while depth > 0 && self.pos < self.text.len() {
            if self.rest().starts_with(b"*/") {
                depth -= 1;
                self.pos += 2;
            } else if self.language.nested_comments && self.rest().starts_with(b"/*") {
                depth += 1;
                self.pos += 2;
            } else {
                self.pos += 1;
            }
        }
        self.add_token(start, LINE_SYNTAX_COMMENT);
        if depth > 0 { Context::Comment { depth } } else { Context::Code }
    }

    /// Go on to the end of the string of which the token started at `start`.
    fn quoted(&mut self, start: usize, quote: &'static Quote) -> Context {
        let mut closed = false;

        while !closed && self.pos < self.text.len() {
            if quote.has_escapes && self.rest()[0] == b'\\' {
                self.pos = (self.pos + 2).min(self.text.len());
            } else if self.rest().starts_with(quote.close) {
                self.pos += quote.close.len();
                closed = true;
            } else {
                self.pos += 1;
            }
        }
        self.add_token(start, LINE_SYNTAX_STRING);
        if closed || !quote.spans_lines { Context::Code } else { Context::Quoted(quote) }
    }

    /// Go on behind the next piece of code, comment or string.
    fn code(&mut self) -> Context {
        let language = self.language;
        let start = self.pos;
        let first = self.text[start];
        let previous = start.checked_sub(1).map(|previous| self.text[previous]);
        let starts_word = previous.is_none_or(|c| c.is_ascii_whitespace() || c == b';');

        if !language.line_comment.is_empty() && self.rest().starts_with(language.line_comment) && (starts_word || !language.comment_starts_word) {
            self.pos = self.text.len();
            self.add_token(start, LINE_SYNTAX_COMMENT);
            return Context::Code;
        }
        if language.block_comments && self.rest().starts_with(b"/*") {
            self.pos += 2;
            return self.comment(start, 1);
        }
        if !(language.quotes_in_words && previous.is_some_and(is_word_byte)) {
            if let Some(quote) = language.quotes.iter().find(|quote| self.rest().starts_with(quote.open)) {
                self.pos += quote.open.len();
                return self.quoted(start, quote);
            }
        }

        if language.lifetimes && first == b'\'' {
            self.character_or_lifetime();
        } else if first.is_ascii_digit() {
            self.number();
        } else if self.is_part_of_word(first) {
            self.word();
        } else {
            self.pos += 1;
        }
        Context::Code
    }

    fn character_or_lifetime(&mut self) {
        static CHARACTER: Quote = quote(b"'");
        let start = self.pos;
        let is_character = match self.rest().get(1) {
            Some(b'\\') => true,
            Some(&c) => self.rest().get(1 + utf8_char_length(c)) == Some(&b'\''),
            None => false,
        };

        self.pos += 1;
        if is_character {
            self.quoted(start, &CHARACTER);
        } else {
            self.skip_while(is_word_byte);
        }
    }

    fn number(&mut self) {
        let start = self.pos;
        let is_hexadecimal = self.rest().starts_with(b"0x") || self.rest().starts_with(b"0X");

        while let Some(&c) = self.rest().first() {
            let next_is_digit = self.rest().get(1).is_some_and(u8::is_ascii_digit);
            let is_exponent_sign = !is_hexadecimal && matches!(c, b'+' | b'-') && matches!(self.text[self.pos - 1], b'e' | b'E');
            let is_separator = c == b'.' || (c == b'\'' && self.language.preprocessor);

            if !(is_word_byte(c) || ((is_separator || is_exponent_sign) && next_is_digit)) {
                break;
            }
            self.pos += 1;
        }
        self.add_token(start, LINE_SYNTAX_NUMBER);
    }

    fn is_part_of_word(&self, c: u8) -> bool {
        is_word_byte(c) || self.language.word_bytes.contains(&c)
    }

    fn word(&mut self) {
        let language = self.language;
        let start = self.pos;
        let is_member = self.text[..start].ends_with(b".") && !self.text[..start].ends_with(b"..");

        self.skip_while(|c| is_word_byte(c) || language.word_bytes.contains(&c));

        let word = &self.text[start..self.pos];
        let is_capitalized = word[0].is_ascii_uppercase() && (word.len() == 1 || word.iter().any(u8::is_ascii_lowercase));

        if language.keywords.binary_search(&word).is_ok() && (!is_member || word == b"await") {
            self.add_token(start, LINE_SYNTAX_KEYWORD);
        } else if (language.types.binary_search(&word).is_ok() && !is_member) || (language.capitalized_types && is_capitalized) {
            self.add_token(start, LINE_SYNTAX_TYPE);
        }
    }
}

/// The old or the new version of the file that the diff is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Version {
    language: Option<&'static Language>,
    context: Context,
}

impl Version {
    fn tokenize(&mut self, text: &[u8], tokens: &mut Vec<Token>) {
        tokens.clear();
        if let Some(language) = self.language {
            self.context = Lexer { language, text, pos: 0, tokens }.run(self.context);
        }
    }
}

/// The length of the ` `, `-` or `+` in front of a diff line.
const SIGN_LENGTH: usize = 1;

/// Follows a diff and colors the lines of its chunks.
#[derive(Debug, Default)]
pub struct SyntaxHighlighter {
    enabled: bool,
    old: Version,
    new: Version,
    tokens: Vec<Token>,
    cells: Vec<BoxCell>,
}

impl SyntaxHighlighter {
    pub fn new(enabled: bool) -> SyntaxHighlighter {
        SyntaxHighlighter { enabled, ..SyntaxHighlighter::default() }
    }

    pub fn start_file(&mut self) {
        (self.old, self.new) = Default::default();
    }

    /// `header` is the line `--- <path>`.
    pub fn set_old_path(&mut self, header: &[u8]) {
        self.old.language = header.strip_prefix(b"--- ").and_then(find_language);
    }

    /// `header` is the line `+++ <path>`.
    pub fn set_new_path(&mut self, header: &[u8]) {
        self.new.language = header.strip_prefix(b"+++ ").and_then(find_language);
    }

    pub fn start_chunk(&mut self) {
        self.old.context = Context::Code;
        self.new.context = Context::Code;
    }

    /// The cells of the diff line `data` without its first `hidden` bytes, `changed` being the
    /// part marked by the diff highlighter.  `None` if the line is not to be colored, also
    /// because its type is that of a `color` rule of the user.  To be called for all lines of a
    /// chunk, those of each version in their order.
    pub fn line_cells(&mut self, data: &[u8], hidden: usize, type_: LineType, changed: Option<Range<usize>>) -> Option<&[BoxCell]> {
        if !self.enabled {
            return None;
        }
        let (sign, text) = data.split_at_checked(SIGN_LENGTH)?;
        let is_unchanged = sign == b" ";
        let versions_agree = self.old == self.new;

        if is_unchanged && !versions_agree {
            self.old.tokenize(text, &mut self.tokens);
        }
        let (version, plain, highlight) = match sign {
            b"-" => (&mut self.old, LINE_SYNTAX_DEL, LINE_SYNTAX_DEL_HIGHLIGHT),
            b"+" => (&mut self.new, LINE_SYNTAX_ADD, LINE_SYNTAX_ADD_HIGHLIGHT),
            b" " => (&mut self.new, LINE_DEFAULT, LINE_DEFAULT),
            _ => return None,
        };

        version.tokenize(text, &mut self.tokens);
        let language = version.language;
        if is_unchanged && versions_agree {
            self.old = self.new;
        }
        language?;
        if !matches!(type_, LINE_DEFAULT | LINE_DIFF_ADD | LINE_DIFF_DEL) {
            return None;
        }

        let changed = changed.unwrap_or(0..0);
        let mut cells = CellBuilder { cells: &mut self.cells, pos: hidden, changed, plain, highlight };

        cells.cells.clear();
        for (range, token) in &self.tokens {
            cells.add_until(SIGN_LENGTH + range.start, None);
            cells.add_until(SIGN_LENGTH + range.end, Some(*token));
        }
        cells.add_until(data.len(), None);
        cells.finish();
        Some(&self.cells)
    }
}

struct CellBuilder<'a> {
    cells: &'a mut Vec<BoxCell>,
    pos: usize,
    changed: Range<usize>,
    /// The type of the line without tokens.
    plain: LineType,
    /// The type of its changed part.
    highlight: LineType,
}

impl CellBuilder<'_> {
    fn add_until(&mut self, end: usize, token: Option<LineType>) {
        while self.pos < end {
            let is_changed = self.changed.contains(&self.pos);
            let next_border = if is_changed {
                self.changed.end
            } else if self.pos < self.changed.start {
                self.changed.start
            } else {
                end
            };
            let line = if is_changed { self.highlight } else { self.plain };
            let type_ = token.map_or(line, |token| syntax_token_type(token, line));
            let piece_end = end.min(next_border);

            match self.cells.last_mut() {
                Some(last) if last.type_ == type_ => last.length += (piece_end - self.pos) as u32,
                _ => self.cells.push(BoxCell::new(type_, piece_end - self.pos)),
            }
            self.pos = piece_end;
        }
    }

    /// The space behind the text gets the colors of the last cell: end with a plain one.
    fn finish(self) {
        if self.cells.last().is_none_or(|last| last.type_ != self.plain) {
            self.cells.push(BoxCell::new(self.plain, 0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tokens of `lines` as text, marked with the first letter of their type.
    fn tokens(path: &str, lines: &[&str]) -> Vec<Vec<String>> {
        let mut version = Version { language: find_language(path.as_bytes()), context: Context::Code };

        lines
            .iter()
            .map(|line| {
                let mut tokens = Vec::new();

                version.tokenize(line.as_bytes(), &mut tokens);
                tokens
                    .into_iter()
                    .map(|(range, type_)| {
                        let mark = match type_ {
                            LINE_SYNTAX_KEYWORD => 'k',
                            LINE_SYNTAX_TYPE => 't',
                            LINE_SYNTAX_STRING => 's',
                            LINE_SYNTAX_NUMBER => 'n',
                            LINE_SYNTAX_COMMENT => 'c',
                            _ => '?',
                        };
                        format!("{mark}:{}", &line[range])
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn word_lists_are_sorted() {
        for language in &LANGUAGES {
            assert!(language.keywords.is_sorted(), "{:?}", language.files);
            assert!(language.types.is_sorted(), "{:?}", language.files);
        }
    }

    #[test]
    fn languages() {
        let extension = |path: &[u8]| find_language(path).map(|language| language.files[0]);

        assert_eq!(extension(b"b/src/main.rs"), Some(&b"rs"[..]));
        assert_eq!(extension(b"b/with space.py\t"), Some(&b"py"[..]));
        assert_eq!(extension(b"\"b/\\303\\244.go\""), Some(&b"go"[..]));
        assert_eq!(extension(b"b/Makefile"), Some(&b"GNUmakefile"[..]));
        assert_eq!(extension(b"b/.bashrc"), Some(&b".bash_profile"[..]));
        assert_eq!(extension(b"/dev/null"), None);
        assert_eq!(extension(b"b/dir.rs/README"), None);
        assert_eq!(extension(b""), None);
    }

    #[test]
    fn rust() {
        assert_eq!(
            tokens("a.rs", &["fn f<'a>(x: &'a str) -> Vec<u8> { 'x'; '\\''; '字'; 0..10 } // end"]),
            [["k:fn", "t:str", "t:Vec", "t:u8", "s:'x'", "s:'\\''", "s:'字'", "n:0", "n:10", "c:// end"]]
        );
        assert_eq!(
            tokens("a.rs", &["/* a /* b */", "still */ let x = r#\"a\"b", "c\"# + 1.5e-3;", "x.type.await"]),
            [vec!["c:/* a /* b */"], vec!["c:still */", "k:let", "s:r#\"a\"b"], vec!["s:c\"#", "n:1.5e-3"], vec!["k:await"]]
        );
    }

    #[test]
    fn c() {
        assert_eq!(
            tokens("a.h", &["#include \"x.h\"", " * in a comment */ int x;", "*p = '\"'; /* a", "b */ return 0x1e+1;"]),
            [
                vec!["k:#include", "s:\"x.h\""],
                vec!["c:* in a comment */", "t:int"],
                vec!["s:'\"'", "c:/* a"],
                vec!["c:b */", "k:return", "n:0x1e", "n:1"],
            ]
        );
    }

    #[test]
    fn scripts() {
        assert_eq!(
            tokens("a.py", &["def f(): '''doc", "it's", "''' # end", "x = 'open", "return None"]),
            [vec!["k:def", "s:'''doc"], vec!["s:it's"], vec!["s:'''", "c:# end"], vec!["s:'open"], vec!["k:return", "k:None"]]
        );
        assert_eq!(
            tokens("a.sh", &["if [ $# -gt 1 ]; then echo ${x#y} 'a\\' --if # end"]),
            [["k:if", "n:1", "k:then", "s:'a\\'", "c:# end"]]
        );
        assert_eq!(tokens("a.yml", &["text: don't # it's", "x: 'a' "]), [vec!["c:# it's"], vec!["s:'a'"]]);
        assert_eq!(tokens("a.ts", &["const s = `a", "${b}` as string"]), [vec!["k:const", "s:`a"], vec!["s:${b}`", "k:as", "t:string"]]);
    }

    fn rust_diff() -> SyntaxHighlighter {
        let mut highlighter = SyntaxHighlighter::new(true);

        highlighter.set_old_path(b"--- a/a.rs");
        highlighter.set_new_path(b"+++ b/a.rs");
        highlighter.start_chunk();
        highlighter
    }

    #[test]
    fn cells() {
        let mut highlighter = rust_diff();
        let added = |token| syntax_token_type(token, LINE_SYNTAX_ADD);
        let changed = |token| syntax_token_type(token, LINE_SYNTAX_ADD_HIGHLIGHT);

        assert_eq!(
            highlighter.line_cells(b" let x", 0, LINE_DEFAULT, None).unwrap(),
            [BoxCell::new(LINE_DEFAULT, 1), BoxCell::new(LINE_SYNTAX_KEYWORD, 3), BoxCell::new(LINE_DEFAULT, 2)]
        );
        /* The change covers the end of a token and the start of the next one. */
        assert_eq!(
            highlighter.line_cells(b"+let 12", 0, LINE_DIFF_ADD, Some(3..6)).unwrap(),
            [
                BoxCell::new(LINE_SYNTAX_ADD, 1),
                BoxCell::new(added(LINE_SYNTAX_KEYWORD), 2),
                BoxCell::new(changed(LINE_SYNTAX_KEYWORD), 1),
                BoxCell::new(LINE_SYNTAX_ADD_HIGHLIGHT, 1),
                BoxCell::new(changed(LINE_SYNTAX_NUMBER), 1),
                BoxCell::new(added(LINE_SYNTAX_NUMBER), 1),
                BoxCell::new(LINE_SYNTAX_ADD, 0),
            ]
        );
        /* Without the sign */
        assert_eq!(
            highlighter.line_cells(b"-fn", 1, LINE_DIFF_DEL, None).unwrap(),
            [BoxCell::new(syntax_token_type(LINE_SYNTAX_KEYWORD, LINE_SYNTAX_DEL), 2), BoxCell::new(LINE_SYNTAX_DEL, 0)]
        );
        assert_eq!(highlighter.line_cells(b"+", 1, LINE_DIFF_ADD, None).unwrap(), [BoxCell::new(LINE_SYNTAX_ADD, 0)]);
    }

    #[test]
    fn versions_are_separate() {
        let mut highlighter = rust_diff();
        let keyword = BoxCell::new(LINE_SYNTAX_KEYWORD, 3);

        highlighter.line_cells(b"-/* removed", 0, LINE_DIFF_DEL, None);
        assert_eq!(highlighter.line_cells(b" let", 0, LINE_DEFAULT, None).unwrap()[1], keyword);
        assert_eq!(
            highlighter.line_cells(b"-let", 0, LINE_DIFF_DEL, None).unwrap()[1],
            BoxCell::new(syntax_token_type(LINE_SYNTAX_COMMENT, LINE_SYNTAX_DEL), 3)
        );
        highlighter.line_cells(b" */", 0, LINE_DEFAULT, None);
        assert_eq!(highlighter.old, highlighter.new);

        highlighter.line_cells(b" /* open", 0, LINE_DEFAULT, None);
        highlighter.start_chunk();
        assert_eq!(highlighter.line_cells(b" let", 0, LINE_DEFAULT, None).unwrap()[1], keyword);
    }

    #[test]
    fn lines_that_are_not_colored() {
        let mut highlighter = rust_diff();

        assert_eq!(highlighter.line_cells(b"\\ No newline at end of file", 0, LINE_DIFF_NO_NEWLINE, None), None);
        assert_eq!(highlighter.line_cells(b"", 0, LINE_DEFAULT, None), None);
        /* The context is followed in lines with a color of the user, too. */
        assert_eq!(highlighter.line_cells(b" /* TODO", 0, LINE_NONE, None), None);
        assert!(matches!(highlighter.new.context, Context::Comment { depth: 1 }));

        highlighter.start_file();
        assert_eq!(highlighter.line_cells(b"+fn", 0, LINE_DIFF_ADD, None), None);
        assert_eq!(SyntaxHighlighter::new(false).line_cells(b"+fn", 0, LINE_DIFF_ADD, None), None);
    }
}
