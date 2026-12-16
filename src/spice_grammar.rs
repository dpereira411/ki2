// upstream: eeschema/sim/spice_grammar.h (SPICE_GRAMMAR) and
//   SIM_LIBRARY_SPICE_PARSER::parseFile's parse_tree::parse of
//   libraryGrammar (must<spiceSource>)
// parity_status: same
// local_kind: upstream-native
// divergence: none on terminating parses; the local list guard breaks
//   PEGTL star<seq<sep, item>> non-progressing iterations that spin
//   forever upstream (e.g. `.model x CPL a=1` where token matches empty
//   after cplSep). This is a direct PEGTL-semantics evaluation of the
//   library grammar over the raw byte stream (including the
//   rewind_mode::{required,active,dontcare} partial-consumption
//   positions that drive must<> raise locations)
// local_only_reason: none
// replaced_by: none
// remove_when: none
//
// upstream: TAO_PEGTL_NAMESPACE::internal rules (seq/sor/star/plus/
//   list/opt/until/not_at/must/marker) semantics reproduced locally;
//   PEGTL is a header-only C++ template library, so the small rule
//   evaluator below is the Rust equivalent of the same combinators.
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none

const GARBAGE: &[u8] = b" \t=(),";
const LEADERS: &[u8] = b" \t";
const TRAILERS: &[u8] = b" \t\x0b\x0c";
const SPACE: &[u8] = b" \n\r\t\x0b\x0c";
const TOKEN_EXCLUDED: &[u8] = b" \t=(),;";

const MSG_NEWLINE: &str = "expected newline";
const MSG_SEP: &str = "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)";
const MSG_MODEL_NAME: &str = "expected model name";
const MSG_MODEL_TYPE: &str = "expected model type";
const MSG_UNTIL_ENDS: &str =
    "expected (possibly empty) sequence of Spice lines followed by an .ends line";

pub(crate) type SpiceGrammarError = (usize, usize, String);

/// One selected node of `parse_tree::parse<libraryGrammar,
/// librarySelector>` at the root level, in document order. Nested
/// selected nodes under a `modelUnit` (for example a `.model` or
/// `.include` inside a `.subckt` body) are children of that unit in
/// PEGTL's parse tree and are not visited by
/// `SPICE_LIBRARY_PARSER::parseFile`'s root loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibraryNode {
    Model { name: String, source: String },
    Include { path: String },
}

#[derive(Clone, Copy)]
enum RawLibraryNode {
    Model {
        name: (usize, usize),
        source: (usize, usize),
    },
    Include {
        path: (usize, usize),
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Active,
    Required,
    DontCare,
}

#[derive(Clone, Copy)]
struct Snapshot {
    pos: usize,
    line: usize,
    col: usize,
}

pub(crate) fn library_grammar_error(text: &str) -> Option<SpiceGrammarError> {
    let mut grammar = SpiceGrammar::new(text);
    match grammar.spice_source() {
        Ok(_) => None,
        Err(error) => Some(error),
    }
}

// upstream: SIM_LIBRARY_SPICE_PARSER::parseFile's
//   parse_tree::parse<libraryGrammar, librarySelector> root->children
//   walk — the document-order sequence of root-level modelUnit and
//   dotInclude selected nodes
// parity_status: same
// local_kind: upstream-native
// divergence: none for exercised inputs; upstream unknownLine nodes are
//   selected but ignored by parseFile, so they are not represented here
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn library_nodes(
    text: &str,
) -> Result<Vec<LibraryNode>, SpiceGrammarError> {
    let mut grammar = SpiceGrammar::new(text);
    grammar.spice_source()?;
    Ok(grammar.take_library_nodes())
}

struct SpiceGrammar<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
    root_nodes: Vec<RawLibraryNode>,
    last_model_name_span: Option<(usize, usize)>,
    last_include_path_span: Option<(usize, usize)>,
}

impl<'a> SpiceGrammar<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
            root_nodes: Vec::new(),
            last_model_name_span: None,
            last_include_path_span: None,
        }
    }

    fn byte_slice(&self, span: (usize, usize)) -> String {
        String::from_utf8_lossy(&self.bytes[span.0..span.1]).into_owned()
    }

    fn take_library_nodes(&mut self) -> Vec<LibraryNode> {
        let raw = std::mem::take(&mut self.root_nodes);
        let mut nodes = Vec::with_capacity(raw.len());
        for node in raw {
            match node {
                RawLibraryNode::Model { name, source } => nodes.push(LibraryNode::Model {
                    name: self.byte_slice(name),
                    source: self.byte_slice(source),
                }),
                RawLibraryNode::Include { path } => {
                    nodes.push(LibraryNode::Include {
                        path: self.byte_slice(path),
                    })
                }
            }
        }
        nodes
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pos: self.pos,
            line: self.line,
            col: self.col,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.pos = snapshot.pos;
        self.line = snapshot.line;
        self.col = snapshot.col;
    }

    fn seq_start(&self, mode: Mode) -> (Option<Snapshot>, Mode) {
        if mode == Mode::Required {
            (Some(self.snapshot()), Mode::Active)
        } else {
            (None, mode)
        }
    }

    fn seq_finish(&mut self, saved: Option<Snapshot>, ok: bool) -> bool {
        if !ok {
            if let Some(snapshot) = saved {
                self.restore(snapshot);
            }
        }
        ok
    }

    fn error(&self, message: &str) -> SpiceGrammarError {
        (self.line, self.col, message.to_string())
    }

    fn eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn advance(&mut self, count: usize) {
        for _ in 0..count {
            let Some(&byte) = self.bytes.get(self.pos) else {
                break;
            };
            self.pos += 1;
            if byte == b'\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
        }
    }

    fn bump_one(&mut self) {
        self.advance(1);
    }

    fn match_any(&mut self) -> bool {
        if self.eof() {
            return false;
        }
        self.bump_one();
        true
    }

    fn match_one(&mut self, set: &[u8]) -> bool {
        match self.peek(0) {
            Some(byte) if set.contains(&byte) => {
                self.advance(1);
                true
            }
            _ => false,
        }
    }

    fn match_not_one(&mut self, set: &[u8]) -> bool {
        match self.peek(0) {
            Some(byte) if !set.contains(&byte) => {
                self.advance(1);
                true
            }
            _ => false,
        }
    }

    fn match_bytes(&mut self, literal: &[u8]) -> bool {
        if self.bytes[self.pos..].starts_with(literal) {
            self.advance(literal.len());
            true
        } else {
            false
        }
    }

    fn match_bytes_ci(&mut self, literal: &[u8]) -> bool {
        let end = self.pos + literal.len();
        if end <= self.bytes.len() && self.bytes[self.pos..end].eq_ignore_ascii_case(literal) {
            self.advance(literal.len());
            true
        } else {
            false
        }
    }

    fn match_identifier(&mut self) -> bool {
        match self.peek(0) {
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' => {
                self.advance(1);
            }
            _ => return false,
        }
        while let Some(byte) = self.peek(0) {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                self.advance(1);
            } else {
                break;
            }
        }
        true
    }

    fn plus_one(&mut self, set: &[u8]) -> bool {
        if !self.match_one(set) {
            return false;
        }
        while self.match_one(set) {}
        true
    }

    /// upstream: tao::pegtl::eol with lf_crlf
    fn eol(&mut self) -> bool {
        match self.peek(0) {
            Some(b'\n') => {
                self.advance(1);
                true
            }
            Some(b'\r') if self.peek(1) == Some(b'\n') => {
                self.advance(2);
                true
            }
            _ => false,
        }
    }

    /// upstream: tao::pegtl::eolf with lf_crlf (matches EOF)
    fn eolf(&mut self) -> bool {
        if self.eol() { true } else { self.eof() }
    }

    fn eolf_comment_start(&mut self) -> bool {
        if self.match_one(b";$") {
            return true;
        }
        self.match_bytes(b"//")
    }

    fn until_eolf(&mut self) -> bool {
        while !self.eolf() {
            if self.eof() {
                return false;
            }
            self.bump_one();
        }
        true
    }

    fn eolf_comment(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.eolf_comment_start() && self.until_eolf();
        self.seq_finish(saved, ok)
    }

    fn sor_eolf_eolf_comment(&mut self, mode: Mode) -> bool {
        if self.eolf() {
            true
        } else {
            self.eolf_comment(mode)
        }
    }

    fn not_at<F>(&mut self, mut rule: F) -> bool
    where
        F: FnMut(&mut Self, Mode) -> bool,
    {
        let saved = self.snapshot();
        let matched = rule(self, Mode::Active);
        self.restore(saved);
        !matched
    }

    fn not_at_eolf_comment(&mut self) -> bool {
        self.not_at(|grammar, mode| grammar.eolf_comment(mode))
    }

    fn not_at_space(&mut self) -> bool {
        self.not_at(|grammar, _| grammar.match_one(SPACE))
    }

    fn newline(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok =
            self.sor_eolf_eolf_comment(next) && self.not_at(|grammar, _| grammar.match_one(b"+"));
        self.seq_finish(saved, ok)
    }

    fn not_at_newline(&mut self) -> bool {
        self.not_at(|grammar, mode| grammar.newline(mode))
    }

    /// upstream: commentBackslashContinuation scan star
    fn star_comment_backslash_scan(&mut self) -> bool {
        loop {
            let saved = self.snapshot();
            let ok = self.not_at(|grammar, _| grammar.eolf())
                && self.not_at(|grammar, mode| grammar.backslash_continuation(mode))
                && self.match_any();
            if !ok {
                self.restore(saved);
                break;
            }
        }
        true
    }

    /// upstream: backslashContinuation
    fn backslash_continuation(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.match_bytes(b"\\\\")
            && {
                let _ = self.plus_one(TRAILERS);
                true
            }
            && self.eolf();
        self.seq_finish(saved, ok)
    }

    /// upstream: commentBackslashContinuation
    fn comment_backslash_continuation(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.eolf_comment_start() && {
            let (inner_saved, _inner_next) = self.seq_start(next);
            let mut inner_ok = self.star_comment_backslash_scan();
            if inner_ok {
                inner_ok = self.match_bytes(b"\\\\");
            }
            if inner_ok {
                let _ = self.plus_one(TRAILERS);
                inner_ok = self.eolf();
            }
            self.seq_finish(inner_saved, inner_ok)
        };
        self.seq_finish(saved, ok)
    }

    /// upstream: plusContinuation
    fn plus_continuation(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.sor_eolf_eolf_comment(next)
            && {
                loop {
                    let before = self.pos;
                    if !self.comment_line(Mode::Required) {
                        break;
                    }
                    if self.pos == before {
                        break;
                    }
                }
                true
            }
            && {
                let _ = self.plus_one(LEADERS);
                true
            }
            && self.match_one(b"+");
        self.seq_finish(saved, ok)
    }

    /// upstream: continuation
    fn continuation(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let mut ok = {
            let _ = self.plus_one(GARBAGE);
            true
        };
        if ok {
            ok = if self.backslash_continuation(Mode::Required) {
                true
            } else if self.comment_backslash_continuation(Mode::Required) {
                true
            } else {
                self.plus_continuation(next)
            };
        }
        if ok {
            let _ = self.plus_one(GARBAGE);
        }
        self.seq_finish(saved, ok)
    }

    /// upstream: sep
    fn sep(&mut self, _mode: Mode) -> bool {
        if self.continuation(Mode::Required) {
            while self.continuation(Mode::Required) {}
            return true;
        }
        self.plus_one(GARBAGE)
    }

    fn opt_sep(&mut self) -> bool {
        let _ = self.sep(Mode::Required);
        true
    }

    fn opt_plus_continuation(&mut self) -> bool {
        let _ = self.plus_continuation(Mode::Required);
        true
    }

    /// upstream: commentLine
    fn comment_line(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = {
            let _ = self.plus_one(GARBAGE);
            true
        } && self.match_one(b"*")
            && self.until_eolf();
        self.seq_finish(saved, ok)
    }

    fn not_at_garbage_or_eolf(&mut self) -> bool {
        self.not_at(|grammar, _| grammar.plus_one(GARBAGE) || grammar.eolf())
    }

    /// upstream: modelName
    fn model_name_atom(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.not_at_garbage_or_eolf() && self.match_any();
        self.seq_finish(saved, ok)
    }

    fn model_name(&mut self, mode: Mode) -> bool {
        if !self.model_name_atom(mode) {
            return false;
        }
        while self.model_name_atom(Mode::Required) {}
        true
    }

    fn vdmos_model_type(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.match_bytes_ci(b"vdmos")
            && self.sep(next)
            && (self.match_bytes_ci(b"nchan") || self.match_bytes_ci(b"pchan"));
        self.seq_finish(saved, ok)
    }

    /// upstream: dotModelType
    fn dot_model_type(&mut self, mode: Mode) -> bool {
        if self.vdmos_model_type(Mode::Required) {
            return true;
        }
        self.model_name(mode)
    }

    fn until_cond<F>(&mut self, mode: Mode, mut cond: F) -> bool
    where
        F: FnMut(&mut Self, Mode) -> bool,
    {
        let saved = if mode == Mode::Required {
            Some(self.snapshot())
        } else {
            None
        };
        while !cond(self, Mode::Required) {
            if self.eof() {
                if let Some(snapshot) = saved {
                    self.restore(snapshot);
                }
                return false;
            }
            self.bump_one();
        }
        true
    }

    /// upstream: vectorExpr
    fn vector_expr(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.match_one(b"[")
            && {
                while self.match_not_one(b"]") {}
                true
            }
            && self.match_one(b"]");
        self.seq_finish(saved, ok)
    }

    /// upstream: bracedExpr
    fn braced_expr(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.match_one(b"{")
            && {
                while self.match_not_one(b"}") {}
                true
            }
            && self.match_one(b"}");
        self.seq_finish(saved, ok)
    }

    /// upstream: tokenStart (always succeeds)
    fn token_start(&mut self) -> bool {
        let _ = self.match_one(b"+-");
        let saved = self.snapshot();
        let mut ok = true;
        while self.match_one(b"0123456789.") {}
        ok = ok && self.match_one(b"eE");
        if ok {
            let _ = self.match_one(b"+-");
        }
        if !ok {
            self.restore(saved);
        }
        true
    }

    fn star_token_chars(&mut self) -> bool {
        loop {
            let saved = self.snapshot();
            let ok = self.not_at_eolf()
                && self.not_at(|grammar, mode| grammar.backslash_continuation(mode))
                && self.match_not_one(TOKEN_EXCLUDED);
            if !ok {
                self.restore(saved);
                break;
            }
        }
        true
    }

    fn not_at_eolf(&mut self) -> bool {
        self.not_at(|grammar, _| grammar.eolf())
    }

    /// upstream: token (may match empty)
    fn token(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let _ = self.token_start();
        let ok = self.star_token_chars();
        self.seq_finish(saved, ok)
    }

    /// upstream: paramValue
    fn param_value(&mut self, mode: Mode) -> bool {
        if self.braced_expr(Mode::Required) {
            return true;
        }
        if self.vector_expr(Mode::Required) {
            return true;
        }
        self.token(mode)
    }

    /// upstream: paramValuePair
    fn param_value_pair(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.match_identifier() && self.sep(next) && self.param_value(next);
        self.seq_finish(saved, ok)
    }

    /// upstream: list<Rule, Sep> = seq<Rule, star<seq<Sep, Rule>>>
    fn list_mode<F, S>(&mut self, mode: Mode, mut item: F, mut separator: S) -> bool
    where
        F: FnMut(&mut Self, Mode) -> bool,
        S: FnMut(&mut Self, Mode) -> bool,
    {
        let (saved, next) = self.seq_start(mode);
        let ok = item(self, next);
        if ok {
            loop {
                let iter_saved = self.snapshot();
                let before = self.pos;
                let iteration_ok = separator(self, Mode::Active) && item(self, Mode::Active);
                if !iteration_ok {
                    self.restore(iter_saved);
                    break;
                }
                // Upstream PEGTL star<> does not guard zero-width
                //   iterations; stop instead of hanging (see module header).
                if self.pos == before {
                    break;
                }
            }
        }
        self.seq_finish(saved, ok)
    }

    /// upstream: paramValuePairs
    fn param_value_pairs(&mut self, mode: Mode) -> bool {
        self.list_mode(
            mode,
            |grammar, mode| grammar.param_value_pair(mode),
            |grammar, mode| grammar.sep(mode),
        )
    }

    fn cpl_sep(&mut self, _mode: Mode) -> bool {
        let _ = self.match_one(b" ");
        true
    }

    /// upstream: cplParamValue
    fn cpl_param_value(&mut self, mode: Mode) -> bool {
        if self.list_mode(
            Mode::Required,
            |grammar, mode| grammar.braced_expr(mode),
            |grammar, mode| grammar.cpl_sep(mode),
        ) {
            return true;
        }
        if self.vector_expr(Mode::Required) {
            return true;
        }
        self.list_mode(
            mode,
            |grammar, mode| grammar.token(mode),
            |grammar, mode| grammar.cpl_sep(mode),
        )
    }

    /// upstream: cplParamValuePair
    fn cpl_param_value_pair(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.match_identifier() && self.sep(next) && self.cpl_param_value(next);
        self.seq_finish(saved, ok)
    }

    fn cpl_param_value_pairs(&mut self, mode: Mode) -> bool {
        self.list_mode(
            mode,
            |grammar, mode| grammar.cpl_param_value_pair(mode),
            |grammar, mode| grammar.sep(mode),
        )
    }

    fn opt_sep_param_value_pairs(&mut self) -> bool {
        let saved = self.snapshot();
        let ok = self.sep(Mode::Active) && self.param_value_pairs(Mode::Active);
        if !ok {
            self.restore(saved);
        }
        true
    }

    fn opt_sep_cpl_param_value_pairs(&mut self) -> bool {
        let saved = self.snapshot();
        let ok = self.sep(Mode::Active) && self.cpl_param_value_pairs(Mode::Active);
        if !ok {
            self.restore(saved);
        }
        true
    }

    fn opt_sep_dot_model_type(&mut self) -> bool {
        let saved = self.snapshot();
        let ok = self.sep(Mode::Active) && self.dot_model_type(Mode::Active);
        if !ok {
            self.restore(saved);
        }
        true
    }

    fn ako_cond(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let mut ok = self.match_bytes_ci(b".model") && self.sep(next);
        let mut name_span = None;
        if ok {
            let name_start = self.pos;
            ok = self.model_name(next);
            if ok {
                name_span = Some((name_start, self.pos));
            }
        }
        if ok {
            ok = self.sep(next) && self.match_bytes_ci(b"ako:");
        }
        if ok {
            self.last_model_name_span = name_span;
        }
        self.seq_finish(saved, ok)
    }

    fn cpl_cond(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let mut ok = self.match_bytes_ci(b".model") && self.sep(next);
        let mut name_span = None;
        if ok {
            let name_start = self.pos;
            ok = self.model_name(next);
            if ok {
                name_span = Some((name_start, self.pos));
            }
        }
        if ok {
            ok = self.sep(next) && self.match_bytes_ci(b"CPL");
        }
        if ok {
            self.last_model_name_span = name_span;
        }
        self.seq_finish(saved, ok)
    }

    /// upstream: dotModelAko
    fn dot_model_ako(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let (saved, next) = self.seq_start(mode);
        let _ = self.opt_sep();
        if !self.ako_cond(next) {
            return Ok(self.seq_finish(saved, false));
        }
        let name_span = self.last_model_name_span;
        // must<opt<sep>>, must<modelName>, must<opt<sep, dotModelType>>,
        //   must<opt<sep, paramValuePairs>>, must<opt<sep>>, must<newline>
        let _ = self.opt_sep();
        if !self.model_name(Mode::DontCare) {
            return Err(self.error(MSG_MODEL_NAME));
        }
        self.opt_sep_dot_model_type();
        self.opt_sep_param_value_pairs();
        let _ = self.opt_sep();
        if !self.newline(Mode::DontCare) {
            return Err(self.error(MSG_NEWLINE));
        }
        self.last_model_name_span = name_span;
        Ok(true)
    }

    /// upstream: dotModelCPL
    fn dot_model_cpl(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let (saved, next) = self.seq_start(mode);
        let _ = self.opt_sep();
        if !self.cpl_cond(next) {
            return Ok(self.seq_finish(saved, false));
        }
        let name_span = self.last_model_name_span;
        self.opt_sep_cpl_param_value_pairs();
        let _ = self.opt_sep();
        if !self.newline(Mode::DontCare) {
            return Err(self.error(MSG_NEWLINE));
        }
        self.last_model_name_span = name_span;
        Ok(true)
    }

    /// upstream: dotModel
    fn dot_model(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let (saved, _next) = self.seq_start(mode);
        let _ = self.opt_sep();
        if !self.match_bytes_ci(b".model") {
            return Ok(self.seq_finish(saved, false));
        }
        if !self.sep(Mode::DontCare) {
            return Err(self.error(MSG_SEP));
        }
        let name_start = self.pos;
        if !self.model_name(Mode::DontCare) {
            return Err(self.error(MSG_MODEL_NAME));
        }
        let name_end = self.pos;
        if !self.sep(Mode::DontCare) {
            return Err(self.error(MSG_SEP));
        }
        if !self.dot_model_type(Mode::DontCare) {
            return Err(self.error(MSG_MODEL_TYPE));
        }
        self.opt_sep_param_value_pairs();
        let _ = self.opt_sep();
        if !self.newline(Mode::DontCare) {
            return Err(self.error(MSG_NEWLINE));
        }
        self.last_model_name_span = Some((name_start, name_end));
        Ok(true)
    }

    fn star_ascii_space(&mut self) -> bool {
        while self.match_one(SPACE) {}
        true
    }

    /// upstream: dotSubcktParamValuePair
    fn dot_subckt_param_value_pair(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.not_at_eolf_comment()
            && self.match_identifier()
            && self.star_ascii_space()
            && self.opt_plus_continuation()
            && self.match_one(b"=")
            && self.opt_plus_continuation()
            && self.star_ascii_space()
            && self.param_value(next);
        self.seq_finish(saved, ok)
    }

    fn dot_subckt_param_value_pairs(&mut self, mode: Mode) -> bool {
        self.list_mode(
            mode,
            |grammar, mode| grammar.dot_subckt_param_value_pair(mode),
            |grammar, mode| grammar.sep(mode),
        )
    }

    /// upstream: dotSubcktParamsStart
    fn dot_subckt_params_start(&mut self, mode: Mode) -> bool {
        if self.match_bytes_ci(b"params:") {
            return true;
        }
        let (saved, next) = self.seq_start(mode);
        let ok = self.newline(next) && self.match_bytes_ci(b".param");
        self.seq_finish(saved, ok)
    }

    /// upstream: dotSubcktParams
    fn dot_subckt_params(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let _ = self.dot_subckt_params_start(Mode::Required);
        let _ = self.sep(Mode::Required);
        let ok = self.dot_subckt_param_value_pairs(next);
        self.seq_finish(saved, ok)
    }

    /// upstream: dotSubcktPinName
    fn dot_subckt_pin_name(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.not_at(|grammar, mode| grammar.dot_subckt_params(mode))
            && self.not_at(|grammar, mode| grammar.eolf_comment(mode))
            && self.plus_not_space_any(next);
        self.seq_finish(saved, ok)
    }

    fn seq_not_space_any(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.not_at_space() && self.match_any();
        self.seq_finish(saved, ok)
    }

    fn plus_not_space_any(&mut self, mode: Mode) -> bool {
        if !self.seq_not_space_any(mode) {
            return false;
        }
        loop {
            let before = self.pos;
            if !self.seq_not_space_any(Mode::Required) {
                break;
            }
            if self.pos == before {
                break;
            }
        }
        true
    }

    /// upstream: dotSubcktPinSequence
    fn dot_subckt_pin_sequence(&mut self, mode: Mode) -> bool {
        self.list_mode(
            mode,
            |grammar, mode| grammar.dot_subckt_pin_name(mode),
            |grammar, mode| grammar.sep(mode),
        )
    }

    fn opt_sep_dot_subckt_pin_sequence(&mut self) -> bool {
        let saved = self.snapshot();
        let ok = self.sep(Mode::Active) && self.dot_subckt_pin_sequence(Mode::Active);
        if !ok {
            self.restore(saved);
        }
        true
    }

    fn opt_sep_dot_subckt_params(&mut self) -> bool {
        let saved = self.snapshot();
        let ok = self.sep(Mode::Active) && self.dot_subckt_params(Mode::Active);
        if !ok {
            self.restore(saved);
        }
        true
    }

    /// upstream: dotSubcktEnd
    fn dot_subckt_end(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.opt_sep()
            && self.match_bytes_ci(b".ends")
            && self.until_cond(next, |grammar, mode| grammar.newline(mode));
        self.seq_finish(saved, ok)
    }

    /// upstream: until<dotSubcktEnd, spiceUnit>
    fn until_dot_subckt(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let saved = if mode == Mode::Required {
            Some(self.snapshot())
        } else {
            None
        };
        loop {
            if self.dot_subckt_end(Mode::Required) {
                return Ok(true);
            }
            let next = if mode == Mode::Required {
                Mode::Active
            } else {
                mode
            };
            if !self.spice_unit(next, false)? {
                if let Some(snapshot) = saved {
                    self.restore(snapshot);
                }
                return Ok(false);
            }
        }
    }

    /// upstream: dotSubckt
    fn dot_subckt(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let (saved, _next) = self.seq_start(mode);
        let _ = self.opt_sep();
        if !self.match_bytes_ci(b".subckt") {
            return Ok(self.seq_finish(saved, false));
        }
        if !self.sep(Mode::DontCare) {
            return Err(self.error(MSG_SEP));
        }
        let name_start = self.pos;
        if !self.model_name(Mode::DontCare) {
            return Err(self.error(MSG_MODEL_NAME));
        }
        let name_end = self.pos;
        self.opt_sep_dot_subckt_pin_sequence();
        self.opt_sep_dot_subckt_params();
        let _ = self.opt_sep();
        if !self.newline(Mode::DontCare) {
            return Err(self.error(MSG_NEWLINE));
        }
        if !self.until_dot_subckt(Mode::DontCare)? {
            return Err(self.error(MSG_UNTIL_ENDS));
        }
        self.last_model_name_span = Some((name_start, name_end));
        Ok(true)
    }

    /// upstream: modelUnit
    fn model_unit(&mut self, mode: Mode) -> Result<bool, SpiceGrammarError> {
        let (saved, next) = self.seq_start(mode);
        loop {
            let before = self.pos;
            if !self.comment_line(Mode::Required) {
                break;
            }
            if self.pos == before {
                break;
            }
        }
        let ok = if self.dot_model_ako(Mode::Required)? {
            true
        } else if self.dot_model_cpl(Mode::Required)? {
            true
        } else if self.dot_model(Mode::Required)? {
            true
        } else {
            self.dot_subckt(next)?
        };
        if ok {
            Ok(true)
        } else {
            Ok(self.seq_finish(saved, false))
        }
    }

    /// upstream: dotControl
    fn dot_control(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.opt_sep()
            && self.match_bytes_ci(b".control")
            && self.until_cond(next, |grammar, _| grammar.match_bytes_ci(b".endc"))
            && self.until_cond(next, |grammar, mode| grammar.newline(mode));
        self.seq_finish(saved, ok)
    }

    fn star_not_newline_any(&mut self) -> bool {
        loop {
            let saved = self.snapshot();
            let ok = self.not_at_newline() && self.match_any();
            if !ok {
                self.restore(saved);
                break;
            }
        }
        true
    }

    /// upstream: dotTitle
    fn dot_title(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.opt_sep()
            && self.match_bytes_ci(b".title")
            && self.sep(next)
            && self.star_not_newline_any()
            && self.newline(next);
        self.seq_finish(saved, ok)
    }

    fn star_not_garbage_or_eolf_any(&mut self) -> bool {
        loop {
            let saved = self.snapshot();
            let ok = self.not_at_garbage_or_eolf() && self.match_any();
            if !ok {
                self.restore(saved);
                break;
            }
        }
        true
    }

    /// upstream: dotIncludePath
    fn dot_include_path(&mut self, _mode: Mode) -> bool {
        self.star_not_newline_any()
    }

    /// upstream: quoted dotIncludePathWithoutQuotes /
    ///   dotIncludePathWithoutApostrophes; returns the inner content
    ///   span selected as the dotInclude child in the parse tree
    fn quoted_include_path(&mut self, mode: Mode, quote: u8) -> Option<(usize, usize)> {
        let (saved, _next) = self.seq_start(mode);
        if !self.match_one(&[quote]) {
            self.seq_finish(saved, false);
            return None;
        }
        let start = self.pos;
        while self.match_not_one(&[quote]) {}
        let end = self.pos;
        let ok = self.match_one(&[quote]);
        self.seq_finish(saved, ok);
        ok.then_some((start, end))
    }

    /// upstream: sor<quoted double, quoted single, dotIncludePath>
    fn dot_include_path_sor(&mut self, mode: Mode) -> Option<(usize, usize)> {
        if let Some(span) = self.quoted_include_path(Mode::Required, b'"') {
            return Some(span);
        }
        if let Some(span) = self.quoted_include_path(Mode::Required, b'\'') {
            return Some(span);
        }
        let start = self.pos;
        self.dot_include_path(mode).then_some((start, self.pos))
    }

    /// upstream: dotInclude
    fn dot_include(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let mut ok = self.opt_sep()
            && self.match_bytes_ci(b".inc")
            && self.star_not_garbage_or_eolf_any()
            && self.sep(next);
        let mut path_span = None;
        if ok {
            path_span = self.dot_include_path_sor(next);
            ok = path_span.is_some();
        }
        if ok {
            ok = self.opt_sep() && self.newline(next);
        }
        self.seq_finish(saved, ok);
        if ok {
            self.last_include_path_span = path_span;
        }
        ok
    }

    /// upstream: dotLine
    fn dot_line(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.opt_sep()
            && self.match_one(b".")
            && self.until_cond(next, |grammar, mode| grammar.newline(mode));
        self.seq_finish(saved, ok)
    }

    /// upstream: kLine
    fn k_line(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.opt_sep()
            && self.match_one(b"K")
            && self.until_cond(next, |grammar, mode| grammar.sep(mode))
            && self.match_one(b"L")
            && self.until_cond(next, |grammar, mode| grammar.sep(mode))
            && self.match_one(b"L")
            && self.until_cond(next, |grammar, mode| grammar.sep(mode))
            && self.until_cond(next, |grammar, mode| grammar.newline(mode));
        self.seq_finish(saved, ok)
    }

    fn seq_not_newline_any(&mut self, mode: Mode) -> bool {
        let (saved, _next) = self.seq_start(mode);
        let ok = self.not_at_newline() && self.match_any();
        self.seq_finish(saved, ok)
    }

    fn plus_not_newline_any(&mut self, mode: Mode) -> bool {
        if !self.seq_not_newline_any(mode) {
            return false;
        }
        loop {
            let before = self.pos;
            if !self.seq_not_newline_any(Mode::Required) {
                break;
            }
            if self.pos == before {
                break;
            }
        }
        true
    }

    /// upstream: unknownLine
    fn unknown_line(&mut self, mode: Mode) -> bool {
        let (saved, next) = self.seq_start(mode);
        let ok = self.plus_not_newline_any(next)
            && self.until_cond(next, |grammar, mode| grammar.newline(mode));
        self.seq_finish(saved, ok)
    }

    /// upstream: spiceUnit
    fn spice_unit(&mut self, mode: Mode, root: bool) -> Result<bool, SpiceGrammarError> {
        let unit_start = self.pos;
        if self.model_unit(Mode::Required)? {
            if root {
                if let Some(name) = self.last_model_name_span {
                    self.root_nodes.push(RawLibraryNode::Model {
                        name,
                        source: (unit_start, self.pos),
                    });
                }
            }
            return Ok(true);
        }
        if self.dot_control(Mode::Required) {
            return Ok(true);
        }
        if self.dot_title(Mode::Required) {
            return Ok(true);
        }
        if self.dot_include(Mode::Required) {
            if root {
                if let Some(path) = self.last_include_path_span {
                    self.root_nodes
                        .push(RawLibraryNode::Include { path });
                }
            }
            return Ok(true);
        }
        if self.dot_line(Mode::Required) {
            return Ok(true);
        }
        if self.k_line(Mode::Required) {
            return Ok(true);
        }
        if self.eol() {
            return Ok(true);
        }
        Ok(self.unknown_line(mode))
    }

    /// upstream: spiceSource = star<spiceUnit>
    fn spice_source(&mut self) -> Result<bool, SpiceGrammarError> {
        loop {
            let before = self.pos;
            if !self.spice_unit(Mode::Required, true)? {
                break;
            }
            if self.pos == before {
                break;
            }
        }
        Ok(true)
    }
}
