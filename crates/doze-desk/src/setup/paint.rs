//! A config file's colours, from doze-hcl's scanner: each token's ink, and which identifiers open a block, name it or
//! name an attribute (the scanner knows tokens, not structure, so that is read here from where each token stands).

use std::ops::Range;

use doze_hcl::lex::{Kind, Token, lex};

/// What a stretch of a line is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ink {
    /// Names in an expression (`module.db.url`), and what is not otherwise coloured.
    Plain,
    /// `=`, braces, brackets, commas.
    Punct,
    /// A block's type: `service`, `app`, `module`, `defaults`.
    Block,
    /// A block's labels: `"db"`, `postgres`.
    Label,
    /// An attribute's or an object key's name.
    Key,
    Str,
    Num,
    /// `true`, `false`, `null`.
    Lit,
    Comment,
    /// `${`, `%{`, the `}` that closes them, and the names inside.
    Interp,
    /// `<<EOF` and the `EOF` that ends it.
    Heredoc,
}

/// One line, as drawn: its text (tabs made spaces, no line end) and its coloured stretches (byte ranges of the text,
/// in order, not overlapping; what none covers is [`Ink::Plain`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub spans: Vec<(Range<usize>, Ink)>,
}

/// A block that declares an instance: `service "db" {`, `module postgres "db" {`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The line it is on (0-based).
    pub line: usize,
    /// `app`, `service`, `task`, `container`, `use`, `module`.
    pub kind: String,
    /// The instance's name: the last label.
    pub name: String,
    /// Where that label is in the line's text, quotes and all.
    pub at: Range<usize>,
}

/// The blocks that declare an instance, which a page can open.
const INSTANCE_BLOCKS: [&str; 6] = ["app", "service", "task", "container", "use", "module"];

/// A block header found in the source: the name label's byte range, its kind and its name.
pub(super) type RawHeader = (Range<usize>, String, String);

/// What a bracket opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Body,
    Object,
    Paren,
    Brack,
    /// `${` or `%{`.
    Seq,
}

/// A block header being read: its type, where its quoted label opened and the last label.
#[derive(Debug, Default)]
struct Pending {
    kind: String,
    quote: Option<(usize, String)>,
    label: Option<(Range<usize>, String)>,
}

// fuzz:parser fuzz_hcl_scan
/// The file `src`, painted: its lines and the instance blocks it declares. Any text is taken; nothing fails.
#[must_use]
pub fn paint(src: &str) -> (Vec<Line>, Vec<Header>) {
    let mut p = Painter {
        src: src.as_bytes(),
        toks: lex(src.as_bytes()),
        marks: Vec::new(),
        heads: Vec::new(),
        opens: Vec::new(),
        start: true,
        header: None,
        unclosed: None,
    };
    p.unclosed = unclosed_heredoc(&p.toks);
    p.run();
    super::lines::split(src, &p.marks, &p.heads)
}

struct Painter<'s> {
    src: &'s [u8],
    toks: Vec<Token>,
    marks: Vec<(Range<usize>, Ink)>,
    heads: Vec<RawHeader>,
    opens: Vec<Open>,
    /// The next token starts a statement: an attribute, a block, an object's key.
    start: bool,
    header: Option<Pending>,
    /// The heredoc opener (its token's index) the file never closes.
    unclosed: Option<usize>,
}

/// The first heredoc opener with no end: the scanner reads all after it as the heredoc's text.
fn unclosed_heredoc(toks: &[Token]) -> Option<usize> {
    let mut open = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Kind::OHeredoc => open.push(i),
            Kind::CHeredoc => {
                open.pop();
            }
            _ => {}
        }
    }
    open.first().copied()
}

impl Painter<'_> {
    fn run(&mut self) {
        for i in 0..self.toks.len() {
            let Some(t) = self.toks.get(i).copied() else {
                break;
            };
            if !self.token(i, t) {
                break;
            }
        }
    }

    fn text(&self, t: &Token) -> &str {
        std::str::from_utf8(t.bytes(self.src)).unwrap_or_default()
    }

    fn next_kind(&self, i: usize) -> Option<Kind> {
        self.toks.get(i + 1).map(|t| t.kind)
    }

    fn mark(&mut self, t: &Token, ink: Ink) {
        if t.end > t.start {
            self.marks.push((t.start..t.end, ink));
        }
    }

    /// Paints one token; `false` when the rest of the file has been painted already.
    fn token(&mut self, i: usize, t: Token) -> bool {
        let was_start = std::mem::replace(&mut self.start, false);
        let ink = match t.kind {
            Kind::Eof => return false,
            Kind::Newline => {
                self.header = None;
                self.start = !matches!(self.opens.last(), Some(Open::Paren | Open::Brack));
                return true;
            }
            Kind::Comment => {
                // A line comment ends its line (its `\n` is in it); a block comment leaves the statement where it was.
                self.start = was_start || self.text(&t).ends_with('\n');
                Ink::Comment
            }
            Kind::Slash if self.next_kind(i) == Some(Kind::Star) => {
                // `/*` the scanner found no end for: a comment to the end of the file, as an editor shows it.
                self.marks.push((t.start..self.src.len(), Ink::Comment));
                return false;
            }
            Kind::Invalid if self.text(&t).contains('\n') => {
                // The scanner gave up: the rest, painted roughly.
                let rest = super::lines::rough(self.src, t.start..t.end);
                self.marks.extend(rest);
                return false;
            }
            Kind::OHeredoc if self.unclosed == Some(i) => {
                // A heredoc never closed: the rest is not its text to the eye, so it is painted roughly.
                self.mark(&t, Ink::Heredoc);
                let rest = super::lines::rough(self.src, t.end..self.src.len());
                self.marks.extend(rest);
                return false;
            }
            Kind::OHeredoc | Kind::CHeredoc => Ink::Heredoc,
            Kind::OQuote | Kind::QuotedLit | Kind::CQuote | Kind::StringLit => self.string(t),
            Kind::NumberLit => Ink::Num,
            Kind::TemplateInterp | Kind::TemplateControl => {
                self.opens.push(Open::Seq);
                Ink::Interp
            }
            Kind::TemplateSeqEnd => {
                if self.opens.last() == Some(&Open::Seq) {
                    self.opens.pop();
                }
                Ink::Interp
            }
            Kind::Ident => self.ident(i, &t, was_start),
            _ => self.punct(t),
        };
        self.mark(&t, ink);
        true
    }

    /// A quote, a quoted literal or a heredoc's text: a label while a block header is read.
    fn string(&mut self, t: Token) -> Ink {
        let in_seq = self.opens.contains(&Open::Seq);
        let text = self.text(&t).to_owned();
        let Some(h) = self.header.as_mut().filter(|_| !in_seq) else {
            return Ink::Str;
        };
        match t.kind {
            Kind::OQuote => h.quote = Some((t.start, String::new())),
            Kind::QuotedLit => {
                if let Some((_, s)) = h.quote.as_mut() {
                    s.push_str(&text);
                }
            }
            Kind::CQuote => {
                if let Some((at, s)) = h.quote.take() {
                    h.label = Some((at..t.end, s));
                }
            }
            _ => return Ink::Str,
        }
        Ink::Label
    }

    fn punct(&mut self, t: Token) -> Ink {
        match t.kind {
            Kind::OBrace => {
                let open = match self.header.take() {
                    Some(h) => {
                        if let Some((at, name)) = h.label
                            && INSTANCE_BLOCKS.contains(&h.kind.as_str())
                        {
                            self.heads.push((at, h.kind, name));
                        }
                        Open::Body
                    }
                    None => Open::Object,
                };
                self.opens.push(open);
                self.start = true;
            }
            Kind::CBrace | Kind::CParen | Kind::CBrack => {
                self.opens.pop();
            }
            Kind::OParen => self.opens.push(Open::Paren),
            Kind::OBrack => self.opens.push(Open::Brack),
            Kind::Comma => self.start = self.opens.last() == Some(&Open::Object),
            _ => self.header = None,
        }
        Ink::Punct
    }

    /// An identifier, by where it stands: a block's type or label, a key, a literal, a name in an expression.
    fn ident(&mut self, i: usize, t: &Token, start: bool) -> Ink {
        let word = self.text(t).to_owned();
        let in_seq = self.opens.contains(&Open::Seq);
        if let Some(h) = self.header.as_mut() {
            h.label = Some((t.start..t.end, word));
            return Ink::Label;
        }
        let next = self.next_kind(i);
        let top = self.opens.last().copied();
        if start {
            if next == Some(Kind::Equal) || (next == Some(Kind::Colon) && top == Some(Open::Object))
            {
                return Ink::Key;
            }
            let body = matches!(top, None | Some(Open::Body));
            let opens_block = matches!(next, Some(Kind::Ident | Kind::OQuote | Kind::OBrace));
            if body && !in_seq && opens_block && word != "for" && word != "if" {
                self.header = Some(Pending {
                    kind: word,
                    ..Pending::default()
                });
                return Ink::Block;
            }
        }
        match word.as_str() {
            "true" | "false" | "null" => Ink::Lit,
            _ if in_seq => Ink::Interp,
            _ => Ink::Plain,
        }
    }
}
