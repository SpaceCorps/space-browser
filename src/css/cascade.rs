use super::{
    Budget, CancelToken, Error, Limits, Stats,
    selectors::{self, Key, MatchContext, Selector, SiblingIndex, Specificity},
    syntax::{self, Kind, Token},
};
use crate::html::{Document, NodeId, NodeKind};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

macro_rules! properties {
    ($($variant:ident: $name:literal,$initial:literal,$inherited:literal;)+)=> {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord,Hash)]
        #[repr(u8)]
        pub enum Property{$($variant,)+}
        impl Property{
            pub const ALL:&'static[Self]=&[$(Self::$variant,)+];
            pub const fn name(self)->&'static str{match self{$(Self::$variant=>$name,)+}}
            pub const fn initial(self)->&'static str{match self{$(Self::$variant=>$initial,)+}}
            pub const fn inherited(self)->bool{match self{$(Self::$variant=>$inherited,)+}}
            pub fn from_name(name:&str)->Option<Self>{match name{$($name=>Some(Self::$variant),)+_=>None}}
            fn index(self)->usize{self as usize}
        }
    }
}
properties! {
    Display:"display","inline",false;
    Color:"color","black",true;
    BackgroundColor:"background-color","transparent",false;
    BackgroundImage:"background-image","none",false;
    BackgroundClip:"background-clip","border-box",false;
    FontFamily:"font-family","serif",true;
    FontSize:"font-size","medium",true;
    FontWeight:"font-weight","normal",true;
    FontStyle:"font-style","normal",true;
    LineHeight:"line-height","normal",true;
    TextAlign:"text-align","start",true;
    Visibility:"visibility","visible",true;
    WhiteSpace:"white-space","normal",true;
    LetterSpacing:"letter-spacing","normal",true;
    WordSpacing:"word-spacing","normal",true;
    TextDecorationLine:"text-decoration-line","none",false;
    Opacity:"opacity","1",false;
    Width:"width","auto",false;
    AspectRatio:"aspect-ratio","auto",false;
    Height:"height","auto",false;
    MinWidth:"min-width","auto",false;
    MinHeight:"min-height","auto",false;
    MaxWidth:"max-width","none",false;
    MaxHeight:"max-height","none",false;
    MarginTop:"margin-top","0px",false;
    MarginRight:"margin-right","0px",false;
    MarginBottom:"margin-bottom","0px",false;
    MarginLeft:"margin-left","0px",false;
    PaddingTop:"padding-top","0px",false;
    PaddingRight:"padding-right","0px",false;
    PaddingBottom:"padding-bottom","0px",false;
    PaddingLeft:"padding-left","0px",false;
    BorderTopWidth:"border-top-width","medium",false;
    BorderRightWidth:"border-right-width","medium",false;
    BorderBottomWidth:"border-bottom-width","medium",false;
    BorderLeftWidth:"border-left-width","medium",false;
    BorderTopStyle:"border-top-style","none",false;
    BorderRightStyle:"border-right-style","none",false;
    BorderBottomStyle:"border-bottom-style","none",false;
    BorderLeftStyle:"border-left-style","none",false;
    BorderTopColor:"border-top-color","currentcolor",false;
    BorderRightColor:"border-right-color","currentcolor",false;
    BorderBottomColor:"border-bottom-color","currentcolor",false;
    BorderLeftColor:"border-left-color","currentcolor",false;
    BoxSizing:"box-sizing","content-box",false;
    Position:"position","static",false;
    ZIndex:"z-index","auto",false;
    Isolation:"isolation","auto",false;
    Top:"top","auto",false;
    Right:"right","auto",false;
    Bottom:"bottom","auto",false;
    Left:"left","auto",false;
    OverflowX:"overflow-x","visible",false;
    OverflowY:"overflow-y","visible",false;
    FlexDirection:"flex-direction","row",false;
    FlexWrap:"flex-wrap","nowrap",false;
    JustifyContent:"justify-content","normal",false;
    AlignItems:"align-items","normal",false;
    Gap:"gap","normal",false;
    GridTemplateColumns:"grid-template-columns","none",false;
    GridTemplateRows:"grid-template-rows","none",false;
    GridTemplateAreas:"grid-template-areas","none",false;
    GridAutoFlow:"grid-auto-flow","row",false;
    GridAutoRows:"grid-auto-rows","auto",false;
    GridAutoColumns:"grid-auto-columns","auto",false;
    GridRowStart:"grid-row-start","auto",false;
    GridRowEnd:"grid-row-end","auto",false;
    GridColumnStart:"grid-column-start","auto",false;
    GridColumnEnd:"grid-column-end","auto",false;
    Order:"order","0",false;
    JustifyItems:"justify-items","normal",false;
    JustifySelf:"justify-self","auto",false;
    AlignSelf:"align-self","auto",false;

    Cursor:"cursor","auto",true;
    ObjectFit:"object-fit","fill",false;
    ObjectPosition:"object-position","50% 50%",false;
    BorderRadius:"border-radius","0px",false;
    TextTransform:"text-transform","none",true;
    ListStyleType:"list-style-type","disc",true;
}
const COUNT: usize = Property::ALL.len();
type Style = [u32; COUNT];

#[derive(Clone, Default)]
struct Pool {
    values: Vec<Arc<str>>,
    index: BTreeMap<Arc<str>, u32>,
    bytes: usize,
}
impl Pool {
    fn intern(&mut self, s: &str, b: &Budget) -> Result<u32, Error> {
        b.check_cancel()?;
        if let Some(&id) = self.index.get(s) {
            return Ok(id);
        }
        self.bytes = self
            .bytes
            .checked_add(s.len())
            .filter(|&n| n <= b.limits.max_value_bytes)
            .ok_or(Error::Limit("style value bytes"))?;
        let id = u32::try_from(self.values.len()).map_err(|_| Error::Limit("style values"))?;
        let value: Arc<str> = Arc::from(s);
        self.values.push(value.clone());
        self.index.insert(value, id);
        Ok(id)
    }
    fn get(&self, id: u32) -> &str {
        &self.values[id as usize]
    }
}
#[derive(Clone, Copy)]
enum DeclarationKey {
    Property(Property),
    Deferred(Property),
    DeferredBorder(Property),
    DeferredPadding(Property),
    Custom(u32),
}
#[derive(Clone, Copy)]
struct Declaration {
    property: DeclarationKey,
    value: u32,
    important: bool,
    order: usize,
}
struct Indexed {
    selector: Selector,
    rule: usize,
    proof: Option<selectors::KeyProof>,
}
#[derive(Default)]
struct Sheet {
    needs_siblings: bool,
    needs_class_attributes: bool,
    rules: Vec<Vec<Declaration>>,
    indexed: Vec<Indexed>,
    universal: Vec<usize>,
    tags: BTreeMap<String, Vec<usize>>,
    ids: BTreeMap<String, Vec<usize>>,
    classes: BTreeMap<String, Vec<usize>>,
}
impl Sheet {
    fn add(&mut self, selectors: Vec<Selector>, declarations: Vec<Declaration>) {
        if declarations.is_empty() {
            return;
        }
        let rule = self.rules.len();
        self.rules.push(declarations);
        for selector in selectors {
            self.needs_siblings |= selector.needs_siblings();
            self.needs_class_attributes |= selector.needs_class_attributes();
            let i = self.indexed.len();
            let key = selector.key();
            let proof = match &key {
                Key::Tag(_) => Some(selectors::KeyProof::Tag),
                Key::Id(_, slot) => Some(selectors::KeyProof::Id(*slot)),
                Key::Class(_, slot) => Some(selectors::KeyProof::Class(*slot)),
                Key::Universal => None,
            };
            self.indexed.push(Indexed {
                selector,
                rule,
                proof,
            });
            match key {
                Key::Universal => self.universal.push(i),
                Key::Tag(s) => self.tags.entry(s).or_default().push(i),
                Key::Id(s, _) => self.ids.entry(s).or_default().push(i),
                Key::Class(s, _) => self.classes.entry(s).or_default().push(i),
            }
        }
    }
}
fn wide(s: &str) -> bool {
    matches!(s, "inherit" | "initial" | "unset")
}
fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}
fn number(s: &str, min: f64, max: f64) -> bool {
    finite(s).is_some_and(|x| x >= min && x <= max)
}
fn length(s: &str, negative: bool, auto: bool, percent: bool) -> bool {
    if super::math::is_math(s) {
        return super::math::parse(s).is_some_and(|m| percent || !m.has_percent());
    }
    if auto && s == "auto" {
        return true;
    }
    if finite(s) == Some(0.0) {
        return true;
    }
    for unit in [
        "vmin", "vmax", "rem", "px", "em", "ex", "ch", "vw", "vh", "cm", "mm", "in", "pt", "pc",
        "q", "%",
    ] {
        if unit == "%" && !percent {
            continue;
        }
        if let Some(v) = s.strip_suffix(unit) {
            return finite(v).is_some_and(|v| negative || v >= 0.0);
        }
    }
    false
}
// A single background-position component, or the two-component
// horizontal/vertical position grammar (including reversed keyword pairs).
// A syntactically valid position-only background shorthand resets the color
// to its initial transparent value. Unsupported image/mixed/three-/four-value
// positions are still ignored rather than manufacturing a backdrop.
fn position_only_background(s: &str, tokens: &[Token]) -> bool {
    #[derive(Clone, Copy)]
    enum Component {
        Horizontal,
        Vertical,
        Center,
        Offset,
    }
    let component = |token: &Token| -> Option<Component> {
        match &token.kind {
            Kind::Ident(v) if matches!(v.to_ascii_lowercase().as_str(), "left" | "right") => {
                Some(Component::Horizontal)
            }
            Kind::Ident(v) if matches!(v.to_ascii_lowercase().as_str(), "top" | "bottom") => {
                Some(Component::Vertical)
            }
            Kind::Ident(v) if v.eq_ignore_ascii_case("center") => Some(Component::Center),
            Kind::Number | Kind::Dimension | Kind::Percentage
                if length(
                    &s.get(token.start..token.end)?.to_ascii_lowercase(),
                    true,
                    false,
                    true,
                ) =>
            {
                Some(Component::Offset)
            }
            _ => None,
        }
    };
    let mut parts = tokens.iter().filter(|t| !syntax::space(t));
    let Some(first) = parts.next().and_then(component) else {
        return false;
    };
    let Some(second) = parts.next() else {
        return true;
    };
    let Some(second) = component(second) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    use Component::*;
    matches!(
        (first, second),
        (Horizontal | Center | Offset, Vertical | Center | Offset)
            | (Vertical | Center, Horizontal | Center)
    )
}
fn color(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if "transparent currentcolor black silver gray grey white maroon red purple fuchsia green lime olive yellow navy blue teal aqua orange rebeccapurple aliceblue antiquewhite aquamarine azure beige bisque brown chocolate coral cornflowerblue crimson cyan darkblue darkcyan darkgray darkgrey darkgreen darkmagenta darkorange darkred deeppink deepskyblue dimgray dimgrey gold goldenrod hotpink indigo ivory khaki lavender lightblue lightcyan lightgray lightgrey lightgreen lightpink lightsalmon magenta mintcream moccasin orchid palegreen pink plum salmon seagreen sienna skyblue slategray slategrey snow tan tomato turquoise violet wheat whitesmoke yellowgreen".split_ascii_whitespace().any(|c|c==s){return true;}
    // Conservative rgb()/rgba() subset. Preserve the supported specified value for a later renderer.
    let body = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|v| v.strip_suffix(')'));
    let Some(body) = body else {
        return false;
    };
    let component =
        |x: &str| number(x, -1e9, 1e9) || x.strip_suffix('%').is_some_and(|v| number(v, -1e9, 1e9));
    if body.contains(',') {
        let x = body.split(',').map(str::trim);
        return matches!(x.clone().count(), 3 | 4) && x.into_iter().all(component);
    }
    let mut groups = body.split('/');
    let rgb = groups.next().unwrap();
    let alpha = groups.next();
    groups.next().is_none()
        && rgb.split_whitespace().count() == 3
        && rgb.split_whitespace().all(component)
        && alpha.is_none_or(|v| component(v.trim()))
}
fn border_style(s: &str) -> bool {
    matches!(
        s,
        "none"
            | "hidden"
            | "dotted"
            | "dashed"
            | "solid"
            | "double"
            | "groove"
            | "ridge"
            | "inset"
            | "outset"
    )
}
// Recognize placement metadata only for fallback; no explicit placement is
// attempted by the current grid renderer.
fn grid_line(s: &str) -> bool {
    if s == "auto" {
        return true;
    }
    let tokens = s.split_whitespace().take(4).collect::<Vec<_>>();
    if tokens.is_empty() || tokens.len() > 3 {
        return false;
    }
    let mut span = false;
    let mut number = None;
    let mut name = false;
    for v in tokens {
        if v == "span" {
            if span {
                return false;
            }
            span = true;
        } else if let Ok(n) = v.parse::<i32>() {
            if n == 0 || number.replace(n).is_some() {
                return false;
            }
        } else if !wide(v)
            && v != "auto"
            && !v.is_empty()
            && v.len() <= 128
            && v.bytes()
                .next()
                .is_some_and(|x| x.is_ascii_alphabetic() || x == b'_' || x == b'-')
            && v.bytes()
                .all(|x| x.is_ascii_alphanumeric() || x == b'_' || x == b'-')
        {
            if name {
                return false;
            }
            name = true;
        } else {
            return false;
        }
    }
    (number.is_some() || name) && (!span || number.is_none_or(|n| n > 0))
}
// Record common unsupported track forms as specified strings. The layout
// parser rejects them instead of inventing an intrinsic track size.
fn grid_track_hint(s: &str) -> bool {
    super::grid::recognized_track_list(s)
}
fn allowed(p: Property, s: &str) -> bool {
    use Property::*;
    if wide(s) {
        return true;
    }
    match p {
        Display => matches!(
            s,
            "none"
                | "block"
                | "inline"
                | "inline-block"
                | "flex"
                | "inline-flex"
                | "grid"
                | "inline-grid"
                | "table"
                | "inline-table"
                | "table-row"
                | "table-cell"
                | "table-row-group"
                | "table-header-group"
                | "table-footer-group"
                | "table-caption"
                | "list-item"
                | "contents"
                | "flow-root"
        ),
        Color | BackgroundColor | BorderTopColor | BorderRightColor | BorderBottomColor
        | BorderLeftColor => color(s),
        BackgroundImage => s == "none" || super::gradient::parse(s).is_some(),
        BackgroundClip => matches!(s, "border-box" | "padding-box" | "content-box" | "text"),
        FontFamily => !s.is_empty(), // syntax checked separately below
        FontSize => {
            matches!(
                s,
                "xx-small"
                    | "x-small"
                    | "small"
                    | "medium"
                    | "large"
                    | "x-large"
                    | "xx-large"
                    | "xxx-large"
                    | "smaller"
                    | "larger"
            ) || length(s, false, false, true)
        }
        FontWeight => {
            matches!(s, "normal" | "bold" | "bolder" | "lighter") || number(s, 1.0, 1000.0)
        }
        FontStyle => matches!(s, "normal" | "italic" | "oblique"),
        LineHeight => s == "normal" || number(s, 0.0, 1e9) || length(s, false, false, true),
        TextAlign => matches!(
            s,
            "start" | "end" | "left" | "right" | "center" | "justify" | "match-parent"
        ),
        Visibility => matches!(s, "visible" | "hidden" | "collapse"),
        WhiteSpace => matches!(
            s,
            "normal" | "nowrap" | "pre" | "pre-wrap" | "pre-line" | "break-spaces"
        ),
        LetterSpacing | WordSpacing => s == "normal" || length(s, true, false, false),
        TextTransform => matches!(s, "none" | "uppercase" | "lowercase"),
        ListStyleType => matches!(s, "none" | "disc" | "decimal"),
        TextDecorationLine => {
            s == "none"
                || (!s.is_empty()
                    && s.split_whitespace()
                        .all(|v| matches!(v, "underline" | "overline" | "line-through")))
        }
        Opacity => {
            number(s, 0.0, 1.0) || s.strip_suffix('%').is_some_and(|v| number(v, 0.0, 100.0))
        }
        AspectRatio => s == "auto" || super::aspect::parse(s).is_some(),
        ObjectFit => crate::image_fit::Fit::parse(s).is_some(),
        ObjectPosition => crate::image_fit::Position::parse(s).is_some(),
        BorderRadius => crate::rounded_geometry::Radii::parse(s).is_some(),
        Width | Height | MinWidth | MinHeight => {
            matches!(s, "min-content" | "max-content" | "fit-content")
                || length(s, false, true, true)
        }
        MaxWidth | MaxHeight => {
            matches!(s, "none" | "min-content" | "max-content" | "fit-content")
                || length(s, false, false, true)
        }
        MarginTop | MarginRight | MarginBottom | MarginLeft | Top | Right | Bottom | Left => {
            length(s, true, true, true)
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => length(s, false, false, true),
        BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth => {
            matches!(s, "thin" | "medium" | "thick") || length(s, false, false, false)
        }
        BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle => border_style(s),
        BoxSizing => matches!(s, "content-box" | "border-box"),
        Position => matches!(s, "static" | "relative" | "absolute" | "fixed" | "sticky"),
        ZIndex => {
            s == "auto"
                || s.parse::<i32>()
                    .is_ok_and(|n| (-32768..=32767).contains(&n))
        }
        Isolation => matches!(s, "auto" | "isolate"),
        OverflowX | OverflowY => matches!(s, "visible" | "hidden" | "clip" | "scroll" | "auto"),
        FlexDirection => matches!(s, "row" | "row-reverse" | "column" | "column-reverse"),
        FlexWrap => matches!(s, "nowrap" | "wrap" | "wrap-reverse"),
        JustifyContent => matches!(
            s,
            "normal"
                | "start"
                | "end"
                | "center"
                | "left"
                | "right"
                | "flex-start"
                | "flex-end"
                | "space-between"
                | "space-around"
                | "space-evenly"
                | "stretch"
        ),
        AlignItems => matches!(
            s,
            "normal"
                | "start"
                | "end"
                | "center"
                | "self-start"
                | "self-end"
                | "flex-start"
                | "flex-end"
                | "stretch"
                | "baseline"
        ),
        Gap => super::math::parts::<2>(s).is_some_and(|(values, count)| {
            values[..count]
                .iter()
                .all(|v| *v == "normal" || length(v, false, false, true))
        }),
        GridTemplateColumns => s == "none" || grid_track_hint(s),
        // Keep recognized unsupported row/area/implicit settings so layout
        // selects readable normal-flow fallback rather than pretending to place.
        GridTemplateRows => s == "none" || grid_track_hint(s),
        GridTemplateAreas => {
            s == "none"
                || (s.len() <= 512 && (s.starts_with('"') || s.as_bytes().first() == Some(&39)))
        }
        GridAutoFlow => matches!(
            s,
            "row"
                | "column"
                | "dense"
                | "row dense"
                | "column dense"
                | "dense row"
                | "dense column"
        ),
        GridAutoRows | GridAutoColumns => grid_track_hint(s),
        GridRowStart | GridRowEnd | GridColumnStart | GridColumnEnd => grid_line(s),
        Order => s.parse::<i32>().is_ok(),
        JustifyItems | JustifySelf | AlignSelf => matches!(
            s,
            "auto"
                | "normal"
                | "stretch"
                | "start"
                | "end"
                | "center"
                | "self-start"
                | "self-end"
                | "left"
                | "right"
                | "baseline"
        ),

        Cursor => matches!(
            s,
            "auto"
                | "default"
                | "none"
                | "pointer"
                | "text"
                | "wait"
                | "crosshair"
                | "move"
                | "help"
                | "not-allowed"
                | "grab"
                | "grabbing"
                | "zoom-in"
                | "zoom-out"
                | "progress"
                | "alias"
                | "copy"
                | "cell"
                | "context-menu"
        ),
    }
}
fn font_family(t: &[Token]) -> bool {
    let mut have = false;
    let mut quoted = false;
    for tok in syntax::trim(t) {
        match &tok.kind {
            Kind::Space => {}
            Kind::Ident(_) => {
                if quoted {
                    return false;
                }
                have = true;
            }
            Kind::String(_) => {
                if have {
                    return false;
                }
                have = true;
                quoted = true;
            }
            Kind::Comma => {
                if !have {
                    return false;
                }
                have = false;
                quoted = false;
            }
            _ => return false,
        }
    }
    have
}
fn balanced(t: &[Token]) -> bool {
    let mut stack = Vec::new();
    for token in t {
        match token.kind {
            Kind::BadString | Kind::Lbrace | Kind::Rbrace => return false,
            Kind::Lparen => stack.push(b')'),
            Kind::Lbracket => stack.push(b']'),
            Kind::Rparen => {
                if stack.pop() != Some(b')') {
                    return false;
                }
            }
            Kind::Rbracket => {
                if stack.pop() != Some(b']') {
                    return false;
                }
            }
            _ => {}
        }
    }
    stack.is_empty()
}
fn canonical(s: &str, t: &[Token]) -> String {
    let t = syntax::trim(t);
    if t.len() == 1 {
        if let Some(v) = syntax::ident(&t[0]) {
            return v.to_owned();
        }
        if let Kind::Hash(v, _) = &t[0].kind {
            return format!("#{v}");
        }
    }
    syntax::render_value(s, t)
}
fn add_decl(
    out: &mut Vec<Declaration>,
    p: Property,
    value: &str,
    important: bool,
    pool: &mut Pool,
    b: &mut Budget,
) -> Result<(), Error> {
    b.declaration(1)?;
    let value = pool.intern(value, b)?;
    out.push(Declaration {
        property: DeclarationKey::Property(p),
        value,
        important,
        order: b.stats.declarations,
    });
    Ok(())
}
// A deliberately bounded custom-property subset. Names preserve case. A value
// may be a literal or one complete var() with recursively nested fallbacks;
// arbitrary token concatenation and shorthand substitution are not implemented.
const MAX_CUSTOM_VALUE: usize = 4096;
const MAX_CUSTOM_NAMES: usize = 160;
const MAX_CUSTOM_REFS: usize = 128;
const MAX_CUSTOM_ENTRIES: usize = 65_536;
const MAX_VAR_DEPTH: u8 = 16;
fn custom_name(s: &str) -> bool {
    s.starts_with("--")
        && s.len() > 2
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}
fn is_var(t: &[Token], i: usize) -> bool {
    t.get(i)
        .and_then(syntax::ident)
        .is_some_and(|s| s.eq_ignore_ascii_case("var"))
        && t.get(i + 1)
            .is_some_and(|next| next.kind == Kind::Lparen && t[i].end == next.start)
}
fn contains_var(t: &[Token]) -> bool {
    (0..t.len()).any(|i| is_var(t, i))
}
// Defer grammar only when every var() has valid argument syntax. A
// malformed var(foo)/var() is a parse-time bad declaration, not a valid
// reference to an unavailable custom property.
fn valid_var_calls(t: &[Token]) -> bool {
    for i in 0..t.len() {
        if !is_var(t, i) {
            continue;
        }
        let mut tail = t[i + 2..].iter().filter(|tok| !syntax::space(tok));
        if !tail.next().and_then(syntax::ident).is_some_and(custom_name) {
            return false;
        }
        if tail
            .next()
            .is_none_or(|tok| !matches!(tok.kind, Kind::Comma | Kind::Rparen))
        {
            return false;
        }
    }
    true
}
#[derive(Clone)]
enum VarExpr {
    Literal(String),
    Ref {
        name: String,
        fallback: Option<Box<VarExpr>>,
    },
    TransparentMix {
        input: MixInput,
        percent: u8,
    },
    SrgbMix {
        first: MixInput,
        second: MixInput,
        percent: u8,
    },
    Invalid,
}
#[derive(Clone)]
enum MixInput {
    Hex(String),
    Ref(String),
}
struct ParsedVar {
    expr: Arc<VarExpr>,
    refs: Vec<String>,
    border: Option<Box<BorderVar>>,
    padding: Option<Box<PaddingVar>>,
}
// A separate parsed shape for the declaration-specific compound border
// lane. The ordinary variable expression remains unchanged.
struct BorderVar {
    width: String,
    color_name: String,
}
fn border_var_candidate(t: &[Token]) -> bool {
    let t = syntax::trim(t);
    (8..=16).contains(&t.len())
        && t.get(1).is_some_and(syntax::space)
        && t.first().is_some_and(|tok| tok.end.saturating_sub(tok.start) <= 32)
}
fn border_var_expr(raw: &str, t: &[Token]) -> Option<BorderVar> {
    let t = syntax::trim(t);
    if !border_var_candidate(t)
        || t.last()?.end.checked_sub(t.first()?.start)? > 256
    {
        return None;
    }
    let width = canonical(raw, &t[..1]).to_ascii_lowercase();
    if wide(&width) || !allowed(Property::BorderTopWidth, &width) {
        return None;
    }
    let rest = syntax::trim(&t[1..]);
    if !rest.first().and_then(syntax::ident).is_some_and(|s| s.eq_ignore_ascii_case("solid"))
        || !rest.get(1).is_some_and(syntax::space)
    {
        return None;
    }
    let var = syntax::trim(&rest[1..]);
    if !is_var(var, 0) || var.last()?.kind != Kind::Rparen {
        return None;
    }
    let name = syntax::trim(&var[2..var.len() - 1]);
    if name.len() != 1 {
        return None;
    }
    Some(BorderVar {
        width,
        color_name: syntax::ident(&name[0]).filter(|name| custom_name(name))?.to_owned(),
    })
}
// Narrow padding grammar: one nonnegative literal leading value, one
// complete var (optional literal fallback) and optional literal tail.
// A resolved variable may supply one or more flat length components, up to
// four total. No arbitrary token concatenation or nested var fallbacks.
struct PaddingVar {
    top: String,
    variable: VarExpr,
    bottom: Option<String>,
}
fn padding_var_candidate(t: &[Token]) -> bool {
    let t = syntax::trim(t);
    (6..=16).contains(&t.len())
        && t.get(1).is_some_and(syntax::space)
        && t.first().is_some_and(|tok| tok.end.saturating_sub(tok.start) <= 32)
        && is_var(syntax::trim(&t[1..]), 0)
}
fn padding_var_expr(raw: &str, t: &[Token]) -> Option<PaddingVar> {
    let t = syntax::trim(t);
    if !padding_var_candidate(t) || t.last()?.end.checked_sub(t.first()?.start)? > 256 {
        return None;
    }
    let top = canonical(raw, &t[..1]).to_ascii_lowercase();
    if wide(&top) || !allowed(Property::PaddingTop, &top) {
        return None;
    }
    let rest = syntax::trim(&t[1..]);
    let mut depth = 1usize;
    let mut close = None;
    for (i, tok) in rest.iter().enumerate().skip(2) {
        match tok.kind {
            Kind::Lparen => depth += 1,
            Kind::Rparen => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let variable = var_expr(raw, &rest[..=close], 0);
    match &variable {
        VarExpr::Ref { fallback, .. }
            if fallback.as_deref().is_none_or(|expr| matches!(expr, VarExpr::Literal(_))) => {}
        _ => return None,
    }
    let tail = &rest[close + 1..];
    let bottom = if tail.is_empty() {
        None
    } else {
        if !tail.first().is_some_and(syntax::space) {
            return None;
        }
        let tail = syntax::trim(tail);
        if tail.len() != 1 || tail[0].end.checked_sub(tail[0].start)? > 32 {
            return None;
        }
        let value = canonical(raw, tail).to_ascii_lowercase();
        if wide(&value) || !allowed(Property::PaddingBottom, &value) {
            return None;
        }
        Some(value)
    };
    Some(PaddingVar { top, variable, bottom })
}
fn border_var_color(value: &str) -> bool {
    matches!(value, "transparent" | "currentcolor")
        || value.strip_prefix('#').is_some_and(|hex| {
            matches!(hex.len(), 3 | 4 | 6 | 8)
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
        })
}
fn is_transparent_mix(t: &[Token]) -> bool {
    t.first()
        .and_then(syntax::ident)
        .is_some_and(|s| s.eq_ignore_ascii_case("color-mix"))
        && t.get(1)
            .is_some_and(|next| next.kind == Kind::Lparen && t[0].end == next.start)
}
fn mix_input(color: &[Token]) -> Option<MixInput> {
    match color {
        [Token { kind: Kind::Hash(hex, _), .. }]
            if matches!(hex.len(), 3 | 4 | 6 | 8)
                && hex.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Some(MixInput::Hex(format!("#{hex}")))
        }
        t if is_var(t, 0) && t.last().is_some_and(|tok| tok.kind == Kind::Rparen) => {
            let name = syntax::trim(&t[2..t.len() - 1]);
            if name.len() != 1 {
                return None;
            }
            Some(MixInput::Ref(syntax::ident(&name[0]).filter(|name| custom_name(name))?.to_owned()))
        }
        _ => None,
    }
}
// One hex color or one exact var(--name), an explicit integer percentage,
// and either transparent (existing srgb/oklab lane) or a second exact hex
// or whole var in srgb only, with the implied complementary weight.
// No general color-space conversion, nested color functions, contextual
// colors, or arbitrary token concatenation.
fn color_mix_expr(raw: &str, t: &[Token]) -> Option<VarExpr> {
    let t = syntax::trim(t);
    if t.len() > 32 || !is_transparent_mix(t) || t.last()?.kind != Kind::Rparen {
        return None;
    }
    let mut parts = t[2..t.len() - 1].split(|tok| tok.kind == Kind::Comma);
    let space = syntax::trim(parts.next()?);
    let stop = syntax::trim(parts.next()?);
    let second = syntax::trim(parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let mut space = space.iter().filter(|tok| !syntax::space(tok));
    if !space.next().and_then(syntax::ident).is_some_and(|s| s.eq_ignore_ascii_case("in")) {
        return None;
    }
    let interpolation = space.next().and_then(syntax::ident)?;
    let srgb = interpolation.eq_ignore_ascii_case("srgb");
    if (!srgb && !interpolation.eq_ignore_ascii_case("oklab")) || space.next().is_some() {
        return None;
    }
    let percent_token = stop.last()?;
    if percent_token.kind != Kind::Percentage || stop.len() < 3
        || !syntax::space(&stop[stop.len() - 2])
    {
        return None;
    }
    let digits = raw.get(percent_token.start..percent_token.end)?.strip_suffix('%')?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let percent = digits.parse::<u8>().ok().filter(|p| *p <= 100)?;
    let first = mix_input(syntax::trim(&stop[..stop.len() - 1]))?;
    if second.len() == 1
        && syntax::ident(&second[0]).is_some_and(|s| s.eq_ignore_ascii_case("transparent"))
    {
        return Some(VarExpr::TransparentMix { input: first, percent });
    }
    if !srgb {
        return None;
    }
    Some(VarExpr::SrgbMix {
        first,
        second: mix_input(second)?,
        percent,
    })
}
fn hex_rgba(value: &str) -> Option<[u8; 4]> {
    let hex = value.strip_prefix('#')?;
    if !matches!(hex.len(), 3 | 4 | 6 | 8)
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let short = hex.len() <= 4;
    let channel = |i: usize| {
        if short {
            u8::from_str_radix(hex.get(i..i + 1)?, 16).ok().map(|n| n * 17)
        } else {
            u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()
        }
    };
    Some([
        channel(0)?,
        channel(1)?,
        channel(2)?,
        if matches!(hex.len(), 4 | 8) { channel(3)? } else { 255 },
    ])
}
fn mixed_hex(value: &str, percent: u8) -> Option<String> {
    let [r, g, b, alpha] = hex_rgba(value)?;
    // Premultiplied one-color/transparent interpolation retains the source
    // chromatic coordinates in either accepted interpolation space.
    let alpha = (u16::from(alpha) * u16::from(percent) + 50) / 100;
    if alpha == 0 {
        return Some("#00000000".into());
    }
    Some(format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}"))
}
// Interpolate encoded sRGB channels in premultiplied alpha, then
// unpremultiply using the unrounded weighted alpha. The existing display
// color is 8-bit RGBA; nearest-integer rounding is performed only at output.
fn mixed_srgb(first: &str, second: &str, percent: u8) -> Option<String> {
    let a = hex_rgba(first)?;
    let b = hex_rgba(second)?;
    let w = u32::from(percent);
    let v = 100u32.checked_sub(w)?;
    let aw = u32::from(a[3]) * w;
    let bw = u32::from(b[3]) * v;
    let denominator = aw + bw;
    let alpha = (denominator + 50) / 100;
    if alpha == 0 {
        return Some("#00000000".into());
    }
    let channel = |i| (u32::from(a[i]) * aw + u32::from(b[i]) * bw + denominator / 2) / denominator;
    let (r, g, b) = (channel(0), channel(1), channel(2));
    Some(format!("#{r:02x}{g:02x}{b:02x}{alpha:02x}"))
}
fn var_expr(raw: &str, t: &[Token], depth: u8) -> VarExpr {
    let t = syntax::trim(t);
    if depth > MAX_VAR_DEPTH {
        return VarExpr::Invalid;
    }
    if let Some(expr) = color_mix_expr(raw, t) {
        return expr;
    }
    if !contains_var(t) {
        return VarExpr::Literal(canonical(raw, t));
    }
    if !is_var(t, 0) || t.last().is_none_or(|x| x.kind != Kind::Rparen) {
        return VarExpr::Invalid;
    }
    let mut level = 1usize;
    let mut comma = None;
    let mut close = None;
    for (i, tok) in t.iter().enumerate().skip(2) {
        match tok.kind {
            Kind::Lparen | Kind::Lbracket | Kind::Lbrace => level += 1,
            Kind::Rparen | Kind::Rbracket | Kind::Rbrace => {
                level = level.saturating_sub(1);
                if level == 0 {
                    close = Some(i);
                    break;
                }
            }
            Kind::Comma if level == 1 && comma.is_none() => comma = Some(i),
            _ => {}
        }
    }
    if close != Some(t.len() - 1) {
        return VarExpr::Invalid;
    }
    let arg = syntax::trim(&t[2..comma.unwrap_or(t.len() - 1)]);
    if arg.len() != 1 {
        return VarExpr::Invalid;
    }
    let Some(name) = syntax::ident(&arg[0]).filter(|s| custom_name(s)) else {
        return VarExpr::Invalid;
    };
    let fallback = comma.map(|i| Box::new(var_expr(raw, &t[i + 1..t.len() - 1], depth + 1)));
    VarExpr::Ref {
        name: name.to_owned(),
        fallback,
    }
}
fn parsed_var(raw: &str, b: &mut Budget) -> Result<ParsedVar, Error> {
    if raw.len() > MAX_CUSTOM_VALUE {
        return Err(Error::Limit("custom property bytes"));
    }
    let t = syntax::lex(raw, b)?;
    // Bound repeated nested subexpression walks, including fallback parsing.
    b.work(t.len().saturating_mul(usize::from(MAX_VAR_DEPTH) + 1))?;
    // Include references in unused fallback branches and in unsupported mixed
    // expressions: those still participate in a same-element dependency cycle.
    let mut refs = Vec::new();
    for i in 0..t.len() {
        if is_var(&t, i)
            && let Some(n) = t[i + 2..]
                .iter()
                .find(|tok| !syntax::space(tok))
                .and_then(syntax::ident)
                .filter(|s| custom_name(s))
        {
            if refs.len() >= MAX_CUSTOM_REFS {
                return Err(Error::Limit("custom property references"));
            }
            refs.push(n.to_owned());
        }
    }
    let expr = Arc::new(if balanced(&t) {
        var_expr(raw, &t, 0)
    } else {
        VarExpr::Invalid
    });
    let border = if border_var_candidate(&t) {
        b.work(raw.len())?;
        border_var_expr(raw, &t).map(Box::new)
    } else {
        None
    };
    let padding = if padding_var_candidate(&t) {
        b.work(raw.len())?;
        padding_var_expr(raw, &t).map(Box::new)
    } else {
        None
    };
    Ok(ParsedVar { expr, refs, border, padding })
}
fn add_variable_decl(
    out: &mut Vec<Declaration>,
    key: DeclarationKey,
    raw: &str,
    important: bool,
    pool: &mut Pool,
    b: &mut Budget,
) -> Result<(), Error> {
    if raw.len() > MAX_CUSTOM_VALUE {
        return Err(Error::Limit("custom property bytes"));
    }
    b.declaration(1)?;
    let value = pool.intern(raw, b)?;
    out.push(Declaration {
        property: key,
        value,
        important,
        order: b.stats.declarations,
    });
    Ok(())
}
fn four(s: &str) -> Option<[&str; 4]> {
    let mut it = s.split_whitespace();
    let a = it.next()?;
    let b = it.next();
    let c = it.next();
    let d = it.next();
    if it.next().is_some() {
        return None;
    }
    Some([
        a,
        b.unwrap_or(a),
        c.unwrap_or(a),
        d.unwrap_or(b.unwrap_or(a)),
    ])
}
fn components(s: &str, t: &[Token], max: usize) -> Option<Vec<String>> {
    let t = syntax::trim(t);
    let mut result = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    for (i, tok) in t.iter().enumerate() {
        match tok.kind {
            Kind::Lparen | Kind::Lbracket => depth += 1,
            Kind::Rparen | Kind::Rbracket => depth = depth.checked_sub(1)?,
            Kind::Space if depth == 0 => {
                if start < i {
                    if result.len() >= max {
                        return None;
                    }
                    result.push(canonical(s, &t[start..i]).to_ascii_lowercase());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    if start < t.len() {
        if result.len() >= max {
            return None;
        }
        result.push(canonical(s, &t[start..]).to_ascii_lowercase());
    }
    Some(result)
}
fn border_values(s: &str, t: &[Token], whole: &str) -> Option<[String; 3]> {
    use Property::*;
    if wide(whole) {
        return Some([whole.into(), whole.into(), whole.into()]);
    }
    let mut values = [None, None, None];
    for component in components(s, t, 3)? {
        if wide(&component) {
            return None;
        }
        let index = if allowed(BorderTopWidth, &component) {
            0
        } else if allowed(BorderTopStyle, &component) {
            1
        } else if allowed(BorderTopColor, &component) {
            2
        } else {
            return None;
        };
        if values[index].is_some() {
            return None;
        }
        values[index] = Some(component);
    }
    let [width, style, color] = values;
    Some([
        width.unwrap_or("medium".into()),
        style.unwrap_or("none".into()),
        color.unwrap_or("currentcolor".into()),
    ])
}
fn segment(
    s: &str,
    t: &[Token],
    out: &mut Vec<Declaration>,
    pool: &mut Pool,
    b: &mut Budget,
) -> Result<(), Error> {
    use Property::*;
    let t = syntax::trim(t);
    if t.is_empty() {
        return Ok(());
    }
    let Some(original_name) = syntax::ident(&t[0]) else {
        b.stats.ignored_declarations += 1;
        return Ok(());
    };
    let name = original_name.to_ascii_lowercase();
    // Legacy spelling is an alias in this explicitly supported clip subset,
    // so both declarations participate in the same winner/importance order.
    let name = if name == "-webkit-background-clip" {
        "background-clip".to_owned()
    } else {
        name
    };
    let rest = syntax::trim(&t[1..]);
    if !rest.first().is_some_and(|t| t.kind == Kind::Colon) {
        b.stats.ignored_declarations += 1;
        return Ok(());
    }
    let mut value = syntax::trim(&rest[1..]);
    let mut important = false;
    if value
        .last()
        .and_then(syntax::ident)
        .is_some_and(|v| v.eq_ignore_ascii_case("important"))
    {
        let earlier = syntax::trim(&value[..value.len() - 1]);
        if earlier.last().is_some_and(|t| t.kind == Kind::Delim('!')) {
            important = true;
            value = syntax::trim(&earlier[..earlier.len() - 1]);
        }
    }
    if (value.is_empty() && !custom_name(original_name)) || !balanced(value) {
        b.stats.ignored_declarations += 1;
        return Ok(());
    }
    let raw = canonical(s, value);
    let lower = raw.to_ascii_lowercase();
    if lower.contains("min(") || lower.contains("max(") || lower.contains("clamp(") {
        b.work(lower.len())?;
    }
    if custom_name(original_name) {
        let custom = pool.intern(original_name, b)?;
        return add_variable_decl(
            out,
            DeclarationKey::Custom(custom),
            &raw,
            important,
            pool,
            b,
        );
    }
    let mix_properties: &[Property] = match name.as_str() {
        "color" => &[Color],
        "background" | "background-color" => &[BackgroundColor],
        "border-color" => &[BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
        "border-top-color" => &[BorderTopColor],
        "border-right-color" => &[BorderRightColor],
        "border-bottom-color" => &[BorderBottomColor],
        "border-left-color" => &[BorderLeftColor],
        _ => &[],
    };
    if !mix_properties.is_empty() && is_transparent_mix(value) {
        b.work(value.len())?;
        if color_mix_expr(s, value).is_some() {
            for &p in mix_properties {
                add_variable_decl(out, DeclarationKey::Deferred(p), &raw, important, pool, b)?;
            }
            if name == "background" {
                add_decl(out, BackgroundImage, "none", important, pool, b)?;
                add_decl(out, BackgroundClip, "border-box", important, pool, b)?;
            }
            return Ok(());
        }
        // Unmodeled mixtures retain the prior literal/deferred behavior.
    }
    // A single whole var in border-color is one color expression, not
    // arbitrary four-value or compound border shorthand substitution.
    if name == "border-color" && contains_var(value) {
        b.work(value.len().saturating_mul(usize::from(MAX_VAR_DEPTH) + 1))?;
        if !valid_var_calls(value) || !matches!(var_expr(s, value, 0), VarExpr::Ref { .. }) {
            b.stats.ignored_declarations += 1;
            return Ok(());
        }
        for &p in mix_properties {
            add_variable_decl(out, DeclarationKey::Deferred(p), &raw, important, pool, b)?;
        }
        return Ok(());
    }
    if contains_var(value)
        && let Some(p) = Property::from_name(&name)
    {
        b.work(value.len())?;
        if !valid_var_calls(value) {
            b.stats.ignored_declarations += 1;
            return Ok(());
        }
        return add_variable_decl(out, DeclarationKey::Deferred(p), &raw, important, pool, b);
    }
    if matches!(name.as_str(), "grid-row" | "grid-column" | "grid-area") {
        let props: &[Property] = match name.as_str() {
            "grid-row" => &[GridRowStart, GridRowEnd],
            "grid-column" => &[GridColumnStart, GridColumnEnd],
            _ => &[GridRowStart, GridColumnStart, GridRowEnd, GridColumnEnd],
        };
        if wide(&lower) {
            for &p in props {
                add_decl(out, p, &lower, important, pool, b)?;
            }
            return Ok(());
        }
        let pieces = lower.split('/').take(5).map(str::trim).collect::<Vec<_>>();
        if pieces.is_empty()
            || pieces.len() > props.len()
            || !pieces.iter().all(|v| grid_line(v) && !wide(v))
        {
            b.stats.ignored_declarations += 1;
            return Ok(());
        }
        for (i, &p) in props.iter().enumerate() {
            add_decl(
                out,
                p,
                pieces.get(i).copied().unwrap_or("auto"),
                important,
                pool,
                b,
            )?;
        }
        return Ok(());
    }
    if name == "font" {
        if wide(&lower) {
            for p in [FontStyle, FontWeight, FontSize, LineHeight, FontFamily] {
                add_decl(out, p, &lower, important, pool, b)?;
            }
            return Ok(());
        }
        // Optional normal/italic/oblique and weight, then mandatory size,
        // optional /line-height and a syntactically valid family list.
        let mut i = 0;
        let mut style = "normal".to_owned();
        let mut weight = "normal".to_owned();
        let mut seen_style = false;
        let mut seen_weight = false;
        let mut size = None;
        while i < value.len() {
            if syntax::space(&value[i]) {
                i += 1;
                continue;
            }
            let word = canonical(s, &value[i..i + 1]).to_ascii_lowercase();
            i += 1;
            if !wide(&word) && allowed(FontSize, &word) && word != "0" {
                size = Some(word);
                break;
            }
            match word.as_str() {
                "normal" => {}
                _ if !seen_style && !wide(&word) && allowed(FontStyle, &word) => {
                    style = word;
                    seen_style = true;
                }
                _ if !seen_weight && !wide(&word) && allowed(FontWeight, &word) => {
                    weight = word;
                    seen_weight = true;
                }
                _ => break,
            }
        }
        let mut tail = syntax::trim(&value[i..]);
        let mut line = "normal".to_owned();
        if tail.first().is_some_and(|t| t.kind == Kind::Delim('/')) {
            tail = syntax::trim(&tail[1..]);
            if let Some(first) = tail.first() {
                line = canonical(s, std::slice::from_ref(first)).to_ascii_lowercase();
                tail = syntax::trim(&tail[1..]);
            } else {
                size = None;
            }
        }
        if let Some(size) = size
            && !wide(&line)
            && allowed(LineHeight, &line)
            && font_family(tail)
        {
            let family = canonical(s, tail);
            for (p, v) in [
                (FontStyle, style),
                (FontWeight, weight),
                (FontSize, size),
                (LineHeight, line),
                (FontFamily, family),
            ] {
                add_decl(out, p, &v, important, pool, b)?;
            }
        } else {
            b.stats.ignored_declarations += 1;
        }
        return Ok(());
    }
    if name == "list-style" {
        // Only a supported single marker type (or CSS-wide keyword) is
        // modeled. Position, images and compound shorthand remain inert.
        if allowed(ListStyleType, &lower) {
            add_decl(out, ListStyleType, &lower, important, pool, b)?;
        } else {
            b.stats.ignored_declarations += 1;
        }
        return Ok(());
    }
    if name == "background" {
        // Supported single-component background shorthands reset every
        // modeled member. This does not implement other background images,
        // placement, multiple layers or variable substitution to gradients.
        if contains_var(value) {
            b.work(value.len().saturating_mul(usize::from(MAX_VAR_DEPTH) + 1))?;
            if !valid_var_calls(value) {
                b.stats.ignored_declarations += 1;
                return Ok(());
            }
            if raw.len() > MAX_CUSTOM_VALUE {
                return Err(Error::Limit("custom property bytes"));
            }
            if matches!(var_expr(s, value, 0), VarExpr::Ref { .. }) {
                add_variable_decl(
                    out,
                    DeclarationKey::Deferred(BackgroundColor),
                    &raw,
                    important,
                    pool,
                    b,
                )?;
                add_decl(out, BackgroundImage, "none", important, pool, b)?;
                add_decl(out, BackgroundClip, "border-box", important, pool, b)?;
                return Ok(());
            }
            b.stats.ignored_declarations += 1;
            return Ok(());
        }
        let components = if wide(&lower) {
            Some([lower.as_str(); 3])
        } else if super::gradient::parse(&lower).is_some() {
            Some(["transparent", lower.as_str(), "border-box"])
        } else if lower == "none" || allowed(BackgroundColor, &lower) {
            Some([
                if lower == "none" {
                    "transparent"
                } else {
                    lower.as_str()
                },
                "none",
                "border-box",
            ])
        } else {
            b.work(value.len())?;
            position_only_background(s, value).then_some(["transparent", "none", "border-box"])
        };
        if let Some([color, image, clip]) = components {
            add_decl(out, BackgroundColor, color, important, pool, b)?;
            add_decl(out, BackgroundImage, image, important, pool, b)?;
            add_decl(out, BackgroundClip, clip, important, pool, b)?;
        } else {
            b.stats.ignored_declarations += 1;
        }
        return Ok(());
    }
    let sides: &[[Property; 3]] = match name.as_str() {
        "border" => &[
            [BorderTopWidth, BorderTopStyle, BorderTopColor],
            [BorderRightWidth, BorderRightStyle, BorderRightColor],
            [BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
            [BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        ],
        "border-top" => &[[BorderTopWidth, BorderTopStyle, BorderTopColor]],
        "border-right" => &[[BorderRightWidth, BorderRightStyle, BorderRightColor]],
        "border-bottom" => &[[BorderBottomWidth, BorderBottomStyle, BorderBottomColor]],
        "border-left" => &[[BorderLeftWidth, BorderLeftStyle, BorderLeftColor]],
        _ => &[],
    };
    if !sides.is_empty() {
        if contains_var(value) {
            b.work(raw.len().saturating_add(value.len()))?;
            if border_var_expr(s, value).is_some() {
                // All modeled members defer the *same complete declaration*.
                // A missing or invalid color then invalidates each winning
                // member, never committing width or style independently.
                for side in sides {
                    for &p in side {
                        add_variable_decl(out, DeclarationKey::DeferredBorder(p), &raw, important, pool, b)?;
                    }
                }
                return Ok(());
            }
        }
        if let Some(values) = border_values(s, value, &lower) {
            for side in sides {
                for (&p, v) in side.iter().zip(&values) {
                    add_decl(out, p, v, important, pool, b)?;
                }
            }
        } else {
            b.stats.ignored_declarations += 1;
        }
        return Ok(());
    }
    let groups: Option<[Property; 4]> = match name.as_str() {
        "margin" => Some([MarginTop, MarginRight, MarginBottom, MarginLeft]),
        "padding" => Some([PaddingTop, PaddingRight, PaddingBottom, PaddingLeft]),
        "inset" => Some([Top, Right, Bottom, Left]),
        "border-width" => Some([
            BorderTopWidth,
            BorderRightWidth,
            BorderBottomWidth,
            BorderLeftWidth,
        ]),
        "border-style" => Some([
            BorderTopStyle,
            BorderRightStyle,
            BorderBottomStyle,
            BorderLeftStyle,
        ]),
        "border-color" => Some([
            BorderTopColor,
            BorderRightColor,
            BorderBottomColor,
            BorderLeftColor,
        ]),
        _ => None,
    };
    if let Some(props) = groups {
        if name == "padding" && padding_var_candidate(value) {
            b.work(raw.len().saturating_add(value.len()))?;
            if padding_var_expr(s, value).is_some() {
                for p in props {
                    add_variable_decl(out, DeclarationKey::DeferredPadding(p), &raw, important, pool, b)?;
                }
                return Ok(());
            }
        }
        let length_group = matches!(
            name.as_str(),
            "margin" | "padding" | "inset" | "border-width"
        );
        let expanded = if length_group {
            super::math::parts::<4>(&lower).map(|(values, count)| {
                let a = values[0];
                let b = if count > 1 { values[1] } else { a };
                let c = if count > 2 { values[2] } else { a };
                let d = if count > 3 { values[3] } else { b };
                [a, b, c, d]
            })
        } else {
            four(&lower)
        };
        if let Some(values) = expanded {
            let has_wide = values.iter().any(|s| wide(s));
            if (!has_wide || wide(&lower)) && props.iter().zip(values).all(|(&p, v)| allowed(p, v))
            {
                for (p, v) in props.into_iter().zip(values) {
                    add_decl(out, p, v, important, pool, b)?;
                }
                return Ok(());
            }
        }
        b.stats.ignored_declarations += 1;
        return Ok(());
    }
    if name == "overflow" {
        let mut it = lower.split_whitespace();
        if let Some(x) = it.next() {
            let y = it.next().unwrap_or(x);
            if it.next().is_none()
                && (!wide(x) && !wide(y) || wide(&lower))
                && allowed(OverflowX, x)
                && allowed(OverflowY, y)
            {
                add_decl(out, OverflowX, x, important, pool, b)?;
                add_decl(out, OverflowY, y, important, pool, b)?;
                return Ok(());
            }
        }
        b.stats.ignored_declarations += 1;
        return Ok(());
    }
    let Some(p) = Property::from_name(&name) else {
        b.stats.ignored_declarations += 1;
        return Ok(());
    };
    let output = if p == FontFamily && !wide(&lower) {
        &raw
    } else {
        &lower
    };
    let invalid_grid_areas = p == GridTemplateAreas
        && !wide(&lower)
        && lower != "none"
        && !value
            .iter()
            .filter(|tok| !syntax::space(tok))
            .all(|tok| matches!(tok.kind, Kind::String(_)));
    // The style cache's context-free path must not reinterpret an unresolved
    // inherited viewport font size at each layout descendant. Preserve its
    // prior fallback until the host supplies an actual CSS viewport.
    let unresolved_font_math = p == FontSize
        && b.viewport.is_none()
        && super::math::parse(output).is_some_and(super::math::Math::needs_viewport);
    if matches!(p, ObjectFit | ObjectPosition | BorderRadius) {
        b.work(output.len())?;
    }
    if !allowed(p, output)
        || unresolved_font_math
        || (p == FontFamily && !wide(&lower) && !font_family(value))
        || invalid_grid_areas
    {
        b.stats.ignored_declarations += 1;
        return Ok(());
    }
    add_decl(out, p, output, important, pool, b)
}
fn declarations(
    s: &str,
    t: &[Token],
    pool: &mut Pool,
    b: &mut Budget,
) -> Result<Vec<Declaration>, Error> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    for (i, tok) in t.iter().enumerate() {
        match tok.kind {
            Kind::Lparen | Kind::Lbracket | Kind::Lbrace => depth += 1,
            Kind::Rparen | Kind::Rbracket | Kind::Rbrace => depth = depth.saturating_sub(1),
            Kind::Semi if depth == 0 => {
                segment(s, &t[start..i], &mut out, pool, b)?;
                start = i + 1;
            }
            _ => {}
        }
    }
    segment(s, &t[start..], &mut out, pool, b)?;
    Ok(out)
}

fn block_end(t: &[Token], start: usize, b: &mut Budget) -> (usize, usize) {
    let mut depth = 1usize;
    for (i, tok) in t.iter().enumerate().skip(start) {
        match tok.kind {
            Kind::Lbrace => depth += 1,
            Kind::Rbrace => {
                depth -= 1;
                if depth == 0 {
                    return (i, i + 1);
                }
            }
            _ => {}
        }
    }
    b.stats.syntax_recoveries += 1;
    (t.len(), t.len())
}
/// Explicit screen dimensions in CSS pixels. No inferred device fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaViewport {
    pub width: u32,
    pub height: u32,
}
impl MediaViewport {
    fn valid(self) -> bool {
        self.width > 0 && self.height > 0 && self.width <= 16_000_000 && self.height <= 16_000_000
    }
}
// A bounded subset of Media Queries 4 comparison grammar. Operators are exact
// source-adjacent tokens; a separated `< =` is never treated as `<=`.
#[derive(Clone, Copy)]
enum MediaComparison {
    Less,
    LessEqual,
    Equal,
    GreaterEqual,
    Greater,
}
impl MediaComparison {
    fn matches(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Self::Less => lhs < rhs,
            Self::LessEqual => lhs <= rhs,
            Self::Equal => lhs == rhs,
            Self::GreaterEqual => lhs >= rhs,
            Self::Greater => lhs > rhs,
        }
    }
}
fn media_operator(t: &[Token]) -> Option<(MediaComparison, &[Token])> {
    let first = t.first()?;
    let inclusive = t
        .get(1)
        .is_some_and(|next| next.kind == Kind::Delim('=') && next.start == first.end);
    let (op, count) = match first.kind {
        Kind::Delim('<') if inclusive => (MediaComparison::LessEqual, 2),
        Kind::Delim('>') if inclusive => (MediaComparison::GreaterEqual, 2),
        Kind::Delim('<') => (MediaComparison::Less, 1),
        Kind::Delim('>') => (MediaComparison::Greater, 1),
        Kind::Delim('=') => (MediaComparison::Equal, 1),
        _ => return None,
    };
    Some((op, syntax::trim(&t[count..])))
}
fn media_px(s: &str, raw: &[Token]) -> Option<f64> {
    if raw.len() != 1 || !matches!(raw[0].kind, Kind::Number | Kind::Dimension) {
        return None;
    }
    let value = canonical(s, raw).to_ascii_lowercase();
    let number = value
        .strip_suffix("px")
        .and_then(finite)
        .or_else(|| (value == "0").then_some(0.0))?;
    (0.0..=16_000_000.0).contains(&number).then_some(number)
}
fn media_dimension(feature: &str, v: MediaViewport) -> Option<f64> {
    if feature.eq_ignore_ascii_case("width") {
        Some(f64::from(v.width))
    } else if feature.eq_ignore_ascii_case("height") {
        Some(f64::from(v.height))
    } else {
        None
    }
}
fn media_clause(s: &str, inner: &[Token], v: MediaViewport) -> bool {
    let Some(first) = inner.first() else {
        return false;
    };
    let rest = syntax::trim(&inner[1..]);
    if let Some(feature) = syntax::ident(first) {
        // Preserve the existing discrete orientation and min/max/equal colon forms.
        if rest.first().is_some_and(|x| x.kind == Kind::Colon) {
            let raw = syntax::trim(&rest[1..]);
            if raw.len() != 1 {
                return false;
            }
            let key = feature.to_ascii_lowercase();
            if key == "orientation" {
                return match canonical(s, raw).to_ascii_lowercase().as_str() {
                    "portrait" => v.height >= v.width,
                    "landscape" => v.width > v.height,
                    _ => false,
                };
            }
            let Some(number) = media_px(s, raw) else {
                return false;
            };
            return match key.as_str() {
                "width" => f64::from(v.width) == number,
                "min-width" => f64::from(v.width) >= number,
                "max-width" => f64::from(v.width) <= number,
                "height" => f64::from(v.height) == number,
                "min-height" => f64::from(v.height) >= number,
                "max-height" => f64::from(v.height) <= number,
                _ => false,
            };
        }
        // Feature-first form: (width <= 900px).
        let Some((op, raw)) = media_operator(rest) else {
            return false;
        };
        return media_dimension(feature, v)
            .zip(media_px(s, raw))
            .is_some_and(|(lhs, rhs)| op.matches(lhs, rhs));
    }
    // Value-first form: (900px >= width). Exactly one comparison; chained
    // ranges, functions, other units, and unsupported features fail closed.
    let Some(lhs) = media_px(s, std::slice::from_ref(first)) else {
        return false;
    };
    let Some((op, raw)) = media_operator(rest) else {
        return false;
    };
    if raw.len() != 1 {
        return false;
    }
    syntax::ident(&raw[0])
        .and_then(|feature| media_dimension(feature, v))
        .is_some_and(|rhs| op.matches(lhs, rhs))
}
// Evaluate only simple conjunctions of screen/all and px dimensions/orientation,
// including single width/height comparisons. Unknown queries are skipped fail-closed.
fn media_matches(s: &str, prelude: &[Token], v: MediaViewport) -> bool {
    let mut t = syntax::trim(prelude);
    if t.first().is_none_or(|x| x.kind != Kind::Delim('@')) {
        return false;
    }
    if t.get(1).is_none_or(|name| {
        t[0].end != name.start
            || !syntax::ident(name).is_some_and(|x| x.eq_ignore_ascii_case("media"))
    }) {
        return false;
    }
    t = syntax::trim(&t[2..]);
    let mut need_and = false;
    if let Some(word) = t.first().and_then(syntax::ident) {
        if !matches!(word.to_ascii_lowercase().as_str(), "screen" | "all") {
            return false;
        }
        t = syntax::trim(&t[1..]);
        if t.is_empty() {
            return true;
        }
        need_and = true;
    }
    let mut clauses = 0;
    while !t.is_empty() {
        if need_and {
            if !t
                .first()
                .and_then(syntax::ident)
                .is_some_and(|x| x.eq_ignore_ascii_case("and"))
            {
                return false;
            }
            t = syntax::trim(&t[1..]);
        }
        if t.first().is_none_or(|x| x.kind != Kind::Lparen) {
            return false;
        }
        let Some(end) = t.iter().position(|x| x.kind == Kind::Rparen) else {
            return false;
        };
        let inner = syntax::trim(&t[1..end]);
        if !media_clause(s, inner, v) {
            return false;
        }
        t = syntax::trim(&t[end + 1..]);
        need_and = true;
        clauses += 1;
        if clauses > 8 {
            return false;
        }
    }
    clauses > 0
}
fn stylesheet(s: &str, sheet: &mut Sheet, pool: &mut Pool, b: &mut Budget) -> Result<(), Error> {
    let t = syntax::lex(s, b)?;
    stylesheet_tokens(s, &t, sheet, pool, b, 0)
}
fn stylesheet_tokens(
    s: &str,
    t: &[Token],
    sheet: &mut Sheet,
    pool: &mut Pool,
    b: &mut Budget,
    nesting: u8,
) -> Result<(), Error> {
    // Reused token slices; each nested pass is charged to work and recursion is capped.
    b.work(t.len())?;
    let mut i = 0usize;
    while i < t.len() {
        if matches!(t[i].kind, Kind::Space | Kind::Semi | Kind::Rbrace) {
            i += 1;
            continue;
        }
        let start = i;
        let at_rule = t[i].kind == Kind::Delim('@');
        let mut depth = 0usize;
        while i < t.len() {
            match t[i].kind {
                Kind::Lparen | Kind::Lbracket => depth += 1,
                Kind::Rparen | Kind::Rbracket => depth = depth.saturating_sub(1),
                Kind::Lbrace | Kind::Semi | Kind::Rbrace if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        if i == t.len() {
            if !at_rule {
                b.rule()?;
                b.stats.ignored_rules += 1;
            } else {
                b.stats.skipped_at_rules += 1;
            }
            break;
        }
        if t[i].kind != Kind::Lbrace {
            if !at_rule {
                b.rule()?;
                b.stats.ignored_rules += 1;
            } else {
                b.stats.skipped_at_rules += 1;
            }
            i += 1;
            continue;
        }
        let prelude = &t[start..i];
        let (end, next) = block_end(t, i + 1, b);
        let body = &t[i + 1..end];
        i = next;
        // Only a supported, matching explicit screen query may expose its nested rules.
        if at_rule {
            if nesting < 8
                && end < t.len()
                && b.viewport.is_some_and(|v| media_matches(s, prelude, v))
            {
                stylesheet_tokens(s, body, sheet, pool, b, nesting + 1)?;
            } else {
                b.stats.skipped_at_rules += 1;
            }
            continue;
        }
        b.rule()?;
        let Some(selectors) = selectors::parse_list(prelude, b)? else {
            b.stats.ignored_rules += 1;
            continue;
        };
        let decls = declarations(s, body, pool, b)?;
        if decls.is_empty() {
            b.stats.ignored_rules += 1;
        }
        sheet.add(selectors, decls);
    }
    Ok(())
}
#[derive(Clone, Copy)]
struct Winner {
    value: u32,
    deferred: bool,
    deferred_border: bool,
    deferred_padding: bool,
    important: bool,
    inline: bool,
    specificity: Specificity,
    order: usize,
}
impl Winner {
    fn key(self) -> (bool, bool, Specificity, usize) {
        (self.important, self.inline, self.specificity, self.order)
    }
}
fn apply(
    decls: &[Declaration],
    specificity: Specificity,
    inline: bool,
    winners: &mut [Option<Winner>; COUNT],
    custom: &mut BTreeMap<u32, Winner>,
    b: &mut Budget,
) -> Result<(), Error> {
    for d in decls {
        b.work(1)?;
        let w = Winner {
            value: d.value,
            deferred: matches!(d.property, DeclarationKey::Deferred(_) | DeclarationKey::DeferredBorder(_) | DeclarationKey::DeferredPadding(_)),
            deferred_border: matches!(d.property, DeclarationKey::DeferredBorder(_)),
            deferred_padding: matches!(d.property, DeclarationKey::DeferredPadding(_)),
            important: d.important,
            inline,
            specificity,
            order: d.order,
        };
        match d.property {
            DeclarationKey::Property(p) | DeclarationKey::Deferred(p) | DeclarationKey::DeferredBorder(p) | DeclarationKey::DeferredPadding(p) => {
                let slot = &mut winners[p.index()];
                if slot.is_none_or(|old| w.key() > old.key()) {
                    *slot = Some(w);
                }
            }
            DeclarationKey::Custom(name) => {
                if !custom.contains_key(&name) && custom.len() >= MAX_CUSTOM_NAMES {
                    return Err(Error::Limit("custom property names"));
                }
                if custom.get(&name).is_none_or(|old| w.key() > old.key()) {
                    custom.insert(name, w);
                }
            }
        }
    }
    Ok(())
}
fn apply_candidates(
    (ids, exact_map): (&[usize], Option<selectors::IndexKind>),
    sheet: &Sheet,
    ctx: &MatchContext<'_>,
    node: NodeId,
    winners: &mut [Option<Winner>; COUNT],
    custom: &mut BTreeMap<u32, Winner>,
    b: &mut Budget,
) -> Result<(), Error> {
    for &i in ids {
        b.work(1)?;
        b.stats.candidate_checks += 1;
        let indexed = &sheet.indexed[i];
        if indexed.selector.matches_indexed(
            ctx,
            node,
            indexed.proof.filter(|p| Some(p.kind()) == exact_map),
            b,
        )? {
            b.stats.matched_selectors += 1;
            apply(
                &sheet.rules[indexed.rule],
                indexed.selector.specificity,
                false,
                winners,
                custom,
                b,
            )?;
        }
    }
    Ok(())
}
// Small UA presentation baseline. Author declarations (including initial/unset)
// still win; this is not a full browser UA stylesheet.
fn ua_value(tag: &str, p: Property, anchor: bool) -> Option<&'static str> {
    use Property::*;
    match (tag, p) {
        ("body", MarginTop | MarginRight | MarginBottom | MarginLeft) => Some("8px"),
        ("p" | "ul" | "ol" | "dl" | "pre" | "blockquote", MarginTop | MarginBottom) => Some("1em"),
        ("ul" | "ol", PaddingLeft) => Some("40px"),
        ("ol", ListStyleType) => Some("decimal"),
        ("ul" | "menu", ListStyleType) => Some("disc"),
        ("dd" | "blockquote", MarginLeft) => Some("40px"),
        ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", MarginTop | MarginBottom) => Some("0.67em"),
        ("h1", FontSize) => Some("2em"),
        ("h2", FontSize) => Some("1.5em"),
        ("h3", FontSize) => Some("1.17em"),
        ("h4", FontSize) => Some("1em"),
        ("h5", FontSize) => Some("0.83em"),
        ("h6", FontSize) => Some("0.67em"),
        ("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "b" | "strong" | "th", FontWeight) => {
            Some("bold")
        }
        ("i" | "em" | "cite", FontStyle) => Some("italic"),
        ("small", FontSize) => Some("0.8em"),
        ("pre", WhiteSpace) => Some("pre"),
        ("pre" | "code" | "kbd" | "samp", FontFamily) => Some("monospace"),
        ("a", Color) if anchor => Some("#0000ee"),
        ("a", TextDecorationLine) if anchor => Some("underline"),
        _ => None,
    }
}
fn font_px(value: &str) -> Option<f64> {
    match value {
        "xx-small" => Some(9.0),
        "x-small" => Some(11.0),
        "small" => Some(13.0),
        "medium" => Some(16.0),
        "large" => Some(18.0),
        "x-large" => Some(24.0),
        "xx-large" => Some(32.0),
        "xxx-large" => Some(48.0),
        "0" => Some(0.0),
        _ => finite(value.strip_suffix("px")?),
    }
}
fn relative_font_px(value: &str, parent: &str, viewport: Option<MediaViewport>) -> Option<f64> {
    let factor = font_px(parent)?;
    let result = if let Some(math) = super::math::parse(value) {
        math.resolve(factor, factor, viewport.map(|v| (v.width, v.height)))?
    } else if value == "larger" {
        factor * 1.2
    } else if value == "smaller" {
        factor / 1.2
    } else if let Some(v) = value.strip_suffix("rem") {
        finite(v)? * 16.0
    } else if let Some(v) = value.strip_suffix("em") {
        finite(v)? * factor
    } else {
        finite(value.strip_suffix('%')?)? * factor / 100.0
    };
    (0.0..=256.0).contains(&result).then_some(result)
}
fn ua_display(tag: &str) -> &'static str {
    match tag {
        "head" | "title" | "base" | "link" | "meta" | "style" | "script" | "template"
        | "noscript" => "none",
        "html" | "body" | "address" | "article" | "aside" | "blockquote" | "div" | "dl" | "dt"
        | "dd" | "details" | "fieldset" | "figcaption" | "figure" | "footer" | "form" | "h1"
        | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hgroup" | "hr" | "main" | "menu"
        | "nav" | "ol" | "p" | "pre" | "section" | "ul" => "block",
        "li" | "summary" => "list-item",
        "table" => "table",
        "caption" => "table-caption",
        "tr" => "table-row",
        "td" | "th" => "table-cell",
        "tbody" => "table-row-group",
        "thead" => "table-header-group",
        "tfoot" => "table-footer-group",
        _ => "inline",
    }
}
/// Resolved author property values over stable DOM IDs. Equal full property
/// records share one fixed-width style; names are a static enum and values are interned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleTable {
    ids: Vec<u32>,
    styles: Vec<Style>,
    values: Vec<Arc<str>>,
    stats: Stats,
    value_bytes: usize,
}
impl StyleTable {
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// Style ID zero is reserved for non-element nodes.
    pub fn style_id(&self, id: NodeId) -> Option<u32> {
        self.ids
            .get(id.index() as usize)
            .copied()
            .filter(|&v| v != 0)
    }
    pub fn get(&self, id: NodeId, p: Property) -> Option<&str> {
        let style = self.styles.get((self.style_id(id)? - 1) as usize)?;
        self.values
            .get(style[p.index()] as usize)
            .map(|v| v.as_ref())
    }
    pub fn style_record_bytes(&self) -> usize {
        std::mem::size_of_val(self.styles.as_slice())
    }
    pub fn node_style_index_bytes(&self) -> usize {
        std::mem::size_of_val(self.ids.as_slice())
    }
    pub fn value_payload_bytes(&self) -> usize {
        self.value_bytes
    }
}
/// Parse embedded style elements in DOM order, then explicitly supplied local author sheets
/// in caller order. Inline attributes attach directly; no external resource fetching occurs.
pub fn compute(doc: &Document, extra: &[&str], limits: Limits) -> Result<StyleTable, Error> {
    compute_internal(doc, &[], extra, limits, None, None)
}
pub fn compute_cancellable(
    doc: &Document,
    extra: &[&str],
    limits: Limits,
    cancel: &CancelToken,
) -> Result<StyleTable, Error> {
    compute_internal(doc, &[], extra, limits, Some(cancel), None)
}
/// Host-validated, already fetched same-document stylesheet bytes, anchored
/// to an actual <link rel=stylesheet> arena node. Does not fetch or authorize.
#[derive(Clone, Copy)]
pub struct LinkedStylesheet<'a> {
    pub node: NodeId,
    pub text: &'a str,
}
fn validate_linked(doc: &Document, linked: &[LinkedStylesheet<'_>]) -> Result<(), Error> {
    if linked.len() > 256 {
        return Err(Error::Limit("linked stylesheets"));
    }
    let mut previous = None;
    for item in linked {
        if previous.is_some_and(|p| p >= item.node) {
            return Err(Error::InvalidLinkedSheet);
        }
        previous = Some(item.node);
        let Some(NodeKind::Element { name, attributes }) = doc.node(item.node).map(|n| &n.kind)
        else {
            return Err(Error::InvalidLinkedSheet);
        };
        let attr = |key: &str| {
            attributes
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(key))
                .map(|a| a.value.as_str())
        };
        if name != "link"
            || !attr("rel").is_some_and(|r| r.trim().eq_ignore_ascii_case("stylesheet"))
            || attr("href").is_none()
            || attr("disabled").is_some()
            || attr("integrity").is_some()
            || !super::anonymous_stylesheet_attribute(attr("crossorigin"))
            || attr("media").is_some_and(|m| {
                !m.is_empty() && !m.eq_ignore_ascii_case("all") && !m.eq_ignore_ascii_case("screen")
            })
            || attr("type").is_some_and(|t| !t.is_empty() && !t.eq_ignore_ascii_case("text/css"))
        {
            return Err(Error::InvalidLinkedSheet);
        }
    }
    Ok(())
}
pub fn compute_linked(
    doc: &Document,
    linked: &[LinkedStylesheet<'_>],
    limits: Limits,
) -> Result<StyleTable, Error> {
    compute_internal(doc, linked, &[], limits, None, None)
}
/// Evaluate supported screen media conditions against the supplied CSS-pixel viewport.
pub fn compute_with_viewport(
    doc: &Document,
    extra: &[&str],
    limits: Limits,
    viewport: MediaViewport,
) -> Result<StyleTable, Error> {
    compute_internal(doc, &[], extra, limits, None, Some(viewport))
}
pub fn compute_linked_with_viewport(
    doc: &Document,
    linked: &[LinkedStylesheet<'_>],
    limits: Limits,
    viewport: MediaViewport,
) -> Result<StyleTable, Error> {
    compute_internal(doc, linked, &[], limits, None, Some(viewport))
}
fn compute_internal(
    doc: &Document,
    linked: &[LinkedStylesheet<'_>],
    extra: &[&str],
    limits: Limits,
    cancel: Option<&CancelToken>,
    viewport: Option<MediaViewport>,
) -> Result<StyleTable, Error> {
    validate_linked(doc, linked)?;
    let (sheet, pool, b) = prepare(doc, linked, extra, limits, cancel, viewport)?;
    finish(doc, &sheet, pool, b)
}
// Original scan/parse order remains the uncached reference and miss path.
fn prepare(
    doc: &Document,
    linked: &[LinkedStylesheet<'_>],
    extra: &[&str],
    limits: Limits,
    cancel: Option<&CancelToken>,
    viewport: Option<MediaViewport>,
) -> Result<(Sheet, Pool, Budget), Error> {
    if viewport.is_some_and(|v| !v.valid()) {
        return Err(Error::InvalidLimits);
    }
    let mut b = Budget::with_cancel(limits, cancel)?;
    b.viewport = viewport;
    let mut sheet = Sheet::default();
    let mut pool = Pool::default();
    let mut linked = linked.iter().peekable();
    for (i, node) in doc.nodes().iter().enumerate() {
        b.work(1)?;
        if linked
            .peek()
            .is_some_and(|item| item.node.index() as usize == i)
        {
            stylesheet(
                linked.next().expect("validated ordered link").text,
                &mut sheet,
                &mut pool,
                &mut b,
            )?;
        }
        if let NodeKind::Element { name, attributes } = &node.kind
            && name == "style"
        {
            let css_type = selectors::attribute(attributes, "type", &mut b)?
                .unwrap_or("")
                .trim();
            let media = selectors::attribute(attributes, "media", &mut b)?
                .unwrap_or("")
                .trim();
            let disabled = selectors::attribute(attributes, "disabled", &mut b)?.is_some();
            if disabled
                || (!css_type.is_empty() && !css_type.eq_ignore_ascii_case("text/css"))
                || (!media.is_empty()
                    && !media.eq_ignore_ascii_case("all")
                    && !media.eq_ignore_ascii_case("screen"))
            {
                b.stats.skipped_style_elements += 1;
                continue;
            }
            let id = NodeId::from_index(i as u32).unwrap();
            let mut size = 0usize;
            let mut pieces = 0;
            let mut only = "";
            for child in doc.children(id) {
                if let Some(NodeKind::Text(s)) = doc.node(child).map(|n| &n.kind) {
                    size = size
                        .checked_add(s.len())
                        .ok_or(Error::Limit("source bytes"))?;
                    if size
                        > b.limits
                            .max_source_bytes
                            .saturating_sub(b.stats.source_bytes)
                    {
                        return Err(Error::Limit("source bytes"));
                    }
                    pieces += 1;
                    only = s;
                }
            }
            if pieces <= 1 {
                stylesheet(only, &mut sheet, &mut pool, &mut b)?;
            } else {
                let mut text = String::with_capacity(size);
                for child in doc.children(id) {
                    if let Some(NodeKind::Text(s)) = doc.node(child).map(|n| &n.kind) {
                        text.push_str(s);
                    }
                }
                stylesheet(&text, &mut sheet, &mut pool, &mut b)?;
            }
        }
    }
    for css in extra {
        b.work(1)?;
        stylesheet(css, &mut sheet, &mut pool, &mut b)?;
    }
    b.stats.indexed_selectors = sheet.indexed.len();
    Ok((sheet, pool, b))
}
type CustomMap = BTreeMap<u32, u32>;
fn cached_var(
    id: u32,
    pool: &Pool,
    cache: &mut BTreeMap<u32, ParsedVar>,
    b: &mut Budget,
) -> Result<(), Error> {
    if let std::collections::btree_map::Entry::Vacant(e) = cache.entry(id) {
        e.insert(parsed_var(pool.get(id), b)?);
    }
    Ok(())
}
fn cycles(
    local: &CustomMap,
    pool: &Pool,
    parsed: &BTreeMap<u32, ParsedVar>,
    b: &mut Budget,
) -> Result<BTreeSet<u32>, Error> {
    let mut result = BTreeSet::new();
    for &start in local.keys() {
        let mut pending = vec![start];
        let mut seen = BTreeSet::new();
        while let Some(n) = pending.pop() {
            if !seen.insert(n) {
                continue;
            }
            let Some(raw) = local.get(&n) else {
                continue;
            };
            for name in &parsed[raw].refs {
                b.work(1 + name.len())?;
                if let Some(&next) = pool.index.get(name.as_str())
                    && local.contains_key(&next)
                {
                    if next == start {
                        result.insert(start);
                    } else if !seen.contains(&next) {
                        pending.push(next);
                    }
                }
            }
        }
    }
    Ok(result)
}
struct VariableResolver<'a> {
    local: &'a CustomMap,
    inherited: &'a CustomMap,
    pool: &'a Pool,
    parsed: &'a BTreeMap<u32, ParsedVar>,
    cycles: BTreeSet<u32>,
    memo: BTreeMap<u32, Option<String>>,
}
impl VariableResolver<'_> {
    fn resolve(&mut self, key: u32, depth: u8, b: &mut Budget) -> Result<Option<String>, Error> {
        if depth > MAX_VAR_DEPTH {
            return Err(Error::Limit("custom property depth"));
        }
        if let Some(value) = self.memo.get(&key) {
            b.work(value.as_ref().map_or(1, |s| s.len() + 1))?;
            return Ok(value.clone());
        }
        let Some(&raw) = self.local.get(&key) else {
            let value = self.inherited.get(&key).map(|id| self.pool.get(*id));
            b.work(value.map_or(1, |s| s.len() + 1))?;
            return Ok(value.map(str::to_owned));
        };
        let value = if self.cycles.contains(&key)
            || matches!(
                self.pool.get(raw).to_ascii_lowercase().as_str(),
                "initial" | "revert" | "revert-layer"
            ) {
            None
        } else {
            let expr = Arc::clone(&self.parsed[&raw].expr);
            self.eval(&expr, depth + 1, b)?
        };
        b.work(value.as_ref().map_or(1, |s| s.len() + 1))?;
        self.memo.insert(key, value.clone());
        Ok(value)
    }
    fn resolve_border_color(
        &mut self,
        border: &BorderVar,
        b: &mut Budget,
    ) -> Result<Option<String>, Error> {
        b.work(border.color_name.len() + 1)?;
        let Some(&key) = self.pool.index.get(border.color_name.as_str()) else {
            return Ok(None);
        };
        let Some(color) = self.resolve(key, 1, b)? else {
            return Ok(None);
        };
        b.work(color.len())?;
        if color.len() > "currentcolor".len() {
            return Ok(None);
        }
        let color = color.to_ascii_lowercase();
        Ok(border_var_color(&color).then_some(color))
    }
    fn resolve_padding(
        &mut self,
        padding: &PaddingVar,
        b: &mut Budget,
    ) -> Result<Option<[String; 4]>, Error> {
        let Some(value) = self.eval(&padding.variable, 0, b)? else {
            return Ok(None);
        };
        b.work(value.len())?;
        if value.len() > 256 {
            return Ok(None);
        }
        let value = value.to_ascii_lowercase();
        let Some((parts, count)) = super::math::parts::<4>(&value) else {
            return Ok(None);
        };
        if count == 0 || count + 1 + usize::from(padding.bottom.is_some()) > 4 {
            return Ok(None);
        }
        // Validate every substituted component before returning any winning
        // side. This preserves computed-invalid semantics for the shorthand.
        b.work(value.len())?;
        if parts[..count].iter().any(|part| wide(part) || !allowed(Property::PaddingLeft, part)) {
            return Ok(None);
        }
        let mut vals = [padding.top.as_str(); 4];
        vals[1..=count].copy_from_slice(&parts[..count]);
        let total = if let Some(bottom) = &padding.bottom {
            vals[count + 1] = bottom;
            count + 2
        } else {
            count + 1
        };
        let expanded = match total {
            2 => [vals[0], vals[1], vals[0], vals[1]],
            3 => [vals[0], vals[1], vals[2], vals[1]],
            4 => vals,
            _ => unreachable!("checked padding component count"),
        };
        b.work(expanded.iter().map(|value| value.len()).sum())?;
        Ok(Some(expanded.map(str::to_owned)))
    }
    fn resolve_mix_input(
        &mut self,
        input: &MixInput,
        depth: u8,
        b: &mut Budget,
    ) -> Result<Option<String>, Error> {
        match input {
            MixInput::Hex(hex) => {
                b.work(hex.len())?;
                Ok(Some(hex.clone()))
            }
            MixInput::Ref(name) => {
                b.work(name.len() + 1)?;
                if let Some(&key) = self.pool.index.get(name.as_str()) {
                    self.resolve(key, depth + 1, b)
                } else {
                    Ok(None)
                }
            }
        }
    }
    fn eval(&mut self, expr: &VarExpr, depth: u8, b: &mut Budget) -> Result<Option<String>, Error> {
        if depth > MAX_VAR_DEPTH {
            return Err(Error::Limit("custom property depth"));
        }
        b.work(1)?;
        match expr {
            VarExpr::Invalid => Ok(None),
            VarExpr::Literal(value) => {
                b.work(value.len())?;
                Ok(Some(value.clone()))
            }
            VarExpr::TransparentMix { input, percent } => {
                let value = self.resolve_mix_input(input, depth, b)?;
                if let Some(value) = value {
                    b.work(value.len() + 9)?;
                    Ok(mixed_hex(&value, *percent))
                } else {
                    Ok(None)
                }
            }
            VarExpr::SrgbMix { first, second, percent } => {
                let Some(first) = self.resolve_mix_input(first, depth, b)? else {
                    return Ok(None);
                };
                let Some(second) = self.resolve_mix_input(second, depth, b)? else {
                    return Ok(None);
                };
                b.work(first.len().saturating_add(second.len()).saturating_add(9))?;
                Ok(mixed_srgb(&first, &second, *percent))
            }
            VarExpr::Ref { name, fallback } => {
                let value = if let Some(&key) = self.pool.index.get(name.as_str()) {
                    self.resolve(key, depth + 1, b)?
                } else {
                    None
                };
                if value.is_some() {
                    Ok(value)
                } else if let Some(fallback) = fallback {
                    self.eval(fallback, depth + 1, b)
                } else {
                    Ok(None)
                }
            }
        }
    }
}
fn resolved_custom(
    winners: &BTreeMap<u32, Winner>,
    parent: &CustomMap,
    pool: &mut Pool,
    parsed: &mut BTreeMap<u32, ParsedVar>,
    b: &mut Budget,
) -> Result<CustomMap, Error> {
    let mut local = CustomMap::new();
    for (&name, w) in winners {
        b.work(pool.get(w.value).len() + 1)?;
        // CSS-wide inherit/unset keep the parent's already-computed value.
        if matches!(
            pool.get(w.value).to_ascii_lowercase().as_str(),
            "inherit" | "unset"
        ) {
            continue;
        }
        cached_var(w.value, pool, parsed, b)?;
        local.insert(name, w.value);
    }
    let results = {
        let mut r = VariableResolver {
            local: &local,
            inherited: parent,
            pool,
            parsed,
            cycles: cycles(&local, pool, parsed, b)?,
            memo: BTreeMap::new(),
        };
        for &key in local.keys() {
            r.resolve(key, 0, b)?;
        }
        r.memo
    };
    b.work(parent.len())?;
    let mut values = parent.clone();
    for (&key, value) in &results {
        if let Some(value) = value {
            values.insert(key, pool.intern(value, b)?);
        } else {
            values.remove(&key);
        }
    }
    if values.len() > MAX_CUSTOM_NAMES {
        return Err(Error::Limit("custom property names"));
    }
    Ok(values)
}

fn finish(
    doc: &Document,
    sheet: &Sheet,
    mut pool: Pool,
    mut b: Budget,
) -> Result<StyleTable, Error> {
    b.check_cancel()?;
    let siblings = if sheet.needs_siblings {
        Some(SiblingIndex::build(doc, &mut b)?)
    } else {
        None
    };
    let class_attributes = if sheet.needs_class_attributes {
        selectors::ClassAttributeIndex::build(doc, &mut b)?
    } else {
        None
    };
    let ctx = MatchContext {
        doc,
        siblings: siblings.as_ref(),
        class_attributes: class_attributes.as_ref(),
    };
    let mut initial = [0; COUNT];
    for &p in Property::ALL {
        initial[p.index()] = pool.intern(p.initial(), &b)?;
    }
    let mut ids = vec![0u32; doc.nodes().len()];
    let mut styles: Vec<Style> = Vec::new();
    let mut shared: BTreeMap<Style, u32> = BTreeMap::new();
    // Lazy index: pages without custom declarations allocate no per-node map.
    let mut custom_ids: Vec<u32> = Vec::new();
    let mut custom_maps: Vec<CustomMap> = vec![CustomMap::new()];
    let mut customs_retained = 0usize;
    let mut parsed_vars = BTreeMap::new();
    for (i, node) in doc.nodes().iter().enumerate() {
        b.work(1)?;
        let NodeKind::Element { name, attributes } = &node.kind else {
            continue;
        };
        b.work(COUNT.saturating_add(name.len()))?;
        let id = NodeId::from_index(i as u32).unwrap();
        let inherited = node
            .parent
            .and_then(|p| ids.get(p.index() as usize))
            .copied()
            .filter(|&s| s != 0)
            .map(|s| styles[(s - 1) as usize])
            .unwrap_or(initial);
        let mut winners = [None; COUNT];
        let mut custom = BTreeMap::new();
        apply_candidates(
            (&sheet.universal, None),
            sheet,
            &ctx,
            id,
            &mut winners,
            &mut custom,
            &mut b,
        )?;
        if let Some(candidates) = sheet.tags.get(name) {
            apply_candidates(
                (candidates, Some(selectors::IndexKind::Tag)),
                sheet,
                &ctx,
                id,
                &mut winners,
                &mut custom,
                &mut b,
            )?;
        }
        let (element_id, inline_style) = selectors::cascade_id_style(attributes, &mut b)?;
        if let Some(name) = element_id {
            b.work(name.len())?;
            if let Some(candidates) = sheet.ids.get(name) {
                apply_candidates(
                    (candidates, Some(selectors::IndexKind::Id)),
                    sheet,
                    &ctx,
                    id,
                    &mut winners,
                    &mut custom,
                    &mut b,
                )?;
            }
        }
        if !sheet.classes.is_empty()
            && let Some(classes) = ctx.class_attribute(id, &mut b)?
        {
            b.work(classes.len())?;
            for class in selectors::classes(classes) {
                // Charge exact token-key lookup separately from the splitting
                // scan. Only this live-element class-map path can prove its
                // stored selector slot, without another class membership scan.
                b.work(class.len().saturating_add(1))?;
                if let Some(candidates) = sheet.classes.get(class) {
                    apply_candidates(
                        (candidates, Some(selectors::IndexKind::Class)),
                        sheet,
                        &ctx,
                        id,
                        &mut winners,
                        &mut custom,
                        &mut b,
                    )?;
                }
            }
        }
        if let Some(inline) = inline_style {
            b.stats.inline_styles += 1;
            let tokens = syntax::lex(inline, &mut b)?;
            let decls = declarations(inline, &tokens, &mut pool, &mut b)?;
            apply(
                &decls,
                Specificity::default(),
                true,
                &mut winners,
                &mut custom,
                &mut b,
            )?;
        }
        let parent_custom = node
            .parent
            .and_then(|id| custom_ids.get(id.index() as usize))
            .copied()
            .unwrap_or(0) as usize;
        let custom_index = if custom.is_empty() {
            parent_custom
        } else {
            let map = resolved_custom(
                &custom,
                &custom_maps[parent_custom],
                &mut pool,
                &mut parsed_vars,
                &mut b,
            )?;
            if map == custom_maps[parent_custom] {
                parent_custom
            } else if map.is_empty() {
                0
            } else {
                customs_retained = customs_retained
                    .checked_add(map.len())
                    .filter(|n| *n <= MAX_CUSTOM_ENTRIES)
                    .ok_or(Error::Limit("custom property retained entries"))?;
                custom_maps.push(map);
                custom_maps.len() - 1
            }
        };
        if custom_index != 0 && custom_ids.is_empty() {
            custom_ids.resize(doc.nodes().len(), 0);
        }
        if !custom_ids.is_empty() {
            custom_ids[i] = custom_index as u32;
        }
        let empty = CustomMap::new();
        let vars = &custom_maps[custom_index];
        let mut values = initial;
        // A maximum of twelve winning border longhands can select this lane.
        // Resolve each distinct full shorthand once for the current element.
        // The memo is local to this one computed style and never retained.
        let mut border_colors: Vec<(u32, Option<String>)> = Vec::new();
        let mut padding_values: Vec<(u32, Option<[String; 4]>)> = Vec::new();
        let anchor = name == "a" && selectors::attribute(attributes, "href", &mut b)?.is_some();
        for &p in Property::ALL {
            let j = p.index();
            if p.inherited() {
                values[j] = inherited[j];
            }
            if let Some(w) = winners[j] {
                let value_id = if w.deferred {
                    cached_var(w.value, &pool, &mut parsed_vars, &mut b)?;
                    let expr = Arc::clone(&parsed_vars[&w.value].expr);
                    let value = {
                        let mut resolver = VariableResolver {
                            local: &empty,
                            inherited: vars,
                            pool: &pool,
                            parsed: &parsed_vars,
                            cycles: BTreeSet::new(),
                            memo: BTreeMap::new(),
                        };
                        if w.deferred_border {
                            if let Some(border) = &parsed_vars[&w.value].border {
                                b.work(border_colors.len())?;
                                let index = if let Some(index) = border_colors.iter().position(|(id, _)| *id == w.value) {
                                    index
                                } else {
                                    let color = resolver.resolve_border_color(border, &mut b)?;
                                    border_colors.try_reserve(1).map_err(|_| Error::Limit("border variable memo"))?;
                                    border_colors.push((w.value, color));
                                    border_colors.len() - 1
                                };
                                if let Some(color) = &border_colors[index].1 {
                                    use Property::*;
                                    let value = match p {
                                        BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth => border.width.as_str(),
                                        BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle => "solid",
                                        BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => color.as_str(),
                                        _ => unreachable!("deferred border property"),
                                    };
                                    b.work(value.len())?;
                                    Some(value.to_owned())
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else if w.deferred_padding {
                            if let Some(padding) = &parsed_vars[&w.value].padding {
                                b.work(padding_values.len())?;
                                let index = if let Some(index) = padding_values.iter().position(|(id, _)| *id == w.value) {
                                    index
                                } else {
                                    let value = resolver.resolve_padding(padding, &mut b)?;
                                    padding_values.try_reserve(1).map_err(|_| Error::Limit("padding variable memo"))?;
                                    padding_values.push((w.value, value));
                                    padding_values.len() - 1
                                };
                                if let Some(values) = &padding_values[index].1 {
                                    let value = match p {
                                        Property::PaddingTop => &values[0],
                                        Property::PaddingRight => &values[1],
                                        Property::PaddingBottom => &values[2],
                                        Property::PaddingLeft => &values[3],
                                        _ => unreachable!("deferred padding property"),
                                    };
                                    b.work(value.len())?;
                                    Some(value.to_owned())
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            resolver.eval(&expr, 0, &mut b)?
                        }
                    };
                    let valid = if let Some(raw) = value {
                        let value = if p == Property::FontFamily && !wide(&raw.to_ascii_lowercase())
                        {
                            raw
                        } else {
                            raw.to_ascii_lowercase()
                        };
                        let family_ok = if p == Property::FontFamily && !wide(&value) {
                            font_family(&syntax::lex(&value, &mut b)?)
                        } else {
                            true
                        };
                        if value.contains("min(")
                            || value.contains("max(")
                            || value.contains("clamp(")
                        {
                            b.work(value.len())?;
                        }
                        let unresolved_font_math = p == Property::FontSize
                            && b.viewport.is_none()
                            && super::math::parse(&value)
                                .is_some_and(super::math::Math::needs_viewport);
                        if matches!(
                            p,
                            Property::ObjectFit | Property::ObjectPosition | Property::BorderRadius
                        ) {
                            b.work(value.len())?;
                        }
                        if allowed(p, &value) && family_ok && !unresolved_font_math {
                            Some(pool.intern(&value, &b)?)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(id) = valid {
                        id
                    } else {
                        if p.inherited() {
                            inherited[j]
                        } else {
                            initial[j]
                        }
                    }
                } else {
                    w.value
                };
                values[j] = match pool.get(value_id) {
                    "inherit" => inherited[j],
                    "initial" => initial[j],
                    "unset" => {
                        if p.inherited() {
                            inherited[j]
                        } else {
                            initial[j]
                        }
                    }
                    _ => value_id,
                };
            } else if p == Property::Display {
                let fallback = if selectors::attribute(attributes, "hidden", &mut b)?.is_some() {
                    "none"
                } else {
                    ua_display(name)
                };
                values[j] = pool.intern(fallback, &b)?;
            } else if let Some(fallback) = ua_value(name, p, anchor) {
                values[j] = pool.intern(fallback, &b)?;
            }
        }
        // Resolve supported relative sizes once, before they can be inherited by
        // nested inline elements. Preserve all absolute and unsupported tokens.
        let fi = Property::FontSize.index();
        let font_math = super::math::is_math(pool.get(values[fi]));
        if font_math {
            b.work(pool.get(values[fi]).len())?;
        }
        if let Some(px) =
            relative_font_px(pool.get(values[fi]), pool.get(inherited[fi]), b.viewport)
        {
            values[fi] = pool.intern(&format!("{px:.3}px"), &b)?;
        } else if font_math {
            // Valid math outside the existing 256px/known-parent/context
            // font lane never leaks an unresolved inherited expression.
            values[fi] = inherited[fi];
        }
        // CSS currentcolor for color itself means inherited color. Other supported color
        // properties use this element's resolved color, without doing RGB/unit conversion.
        let ci = Property::Color.index();
        if pool.get(values[ci]) == "currentcolor" {
            values[ci] = inherited[ci];
        }
        for p in [
            Property::BackgroundColor,
            Property::BorderTopColor,
            Property::BorderRightColor,
            Property::BorderBottomColor,
            Property::BorderLeftColor,
        ] {
            if pool.get(values[p.index()]) == "currentcolor" {
                values[p.index()] = values[ci];
            }
        }
        let style = if let Some(&known) = shared.get(&values) {
            known
        } else {
            if styles.len() >= b.limits.max_styles {
                return Err(Error::Limit("unique styles"));
            }
            let n = (styles.len() + 1) as u32;
            styles.push(values);
            shared.insert(values, n);
            n
        };
        ids[i] = style;
        b.stats.styled_elements += 1;
    }
    // Discard all stylesheet machinery and unused declaration values. Retain only strings
    // actually referenced by the shared final records, in deterministic first-use order.
    let mut map = vec![u32::MAX; pool.values.len()];
    let mut values = Vec::new();
    let mut bytes = 0usize;
    for style in &mut styles {
        b.check_cancel()?;
        for v in style {
            let old = *v as usize;
            if map[old] == u32::MAX {
                let n = values.len() as u32;
                let s = pool.values[old].clone();
                bytes += s.len();
                values.push(s);
                map[old] = n;
            }
            *v = map[old];
        }
    }
    b.check_cancel()?;
    b.stats.unique_styles = styles.len();
    b.stats.unique_values = values.len();
    Ok(StyleTable {
        ids,
        styles,
        values,
        stats: b.stats,
        value_bytes: bytes,
    })
}
/// Explicit host-provided source/parse identity. Not a permission, CSP or SRI
/// validator. The trusted caller still verifies raw source and origin before
/// supplying it, and must change policy identity if parse authorization changes.
#[derive(Clone, Eq, PartialEq)]
pub struct CacheScope {
    origin: String,
    base: String,
    policy: String,
}
impl std::fmt::Debug for CacheScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheScope").finish_non_exhaustive()
    }
}
impl CacheScope {
    pub fn new(origin: &str, base: &str, policy: &str) -> Result<Self, Error> {
        if [(origin, 512), (base, 4096), (policy, 512)]
            .iter()
            .any(|(s, max)| {
                s.is_empty()
                    || s.len() > *max
                    || !s.is_ascii()
                    || s.bytes()
                        .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            })
        {
            return Err(Error::InvalidCacheScope);
        }
        Ok(Self {
            origin: origin.into(),
            base: base.into(),
            policy: policy.into(),
        })
    }
    fn bytes(&self) -> usize {
        self.origin.len() + self.base.len() + self.policy.len()
    }
}
#[derive(Clone, Copy, Debug)]
pub struct CacheLimits {
    pub entries: usize,
    pub max_source_bytes: usize,
    pub max_sources: usize,
    pub max_retained_cost: usize,
}
impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            entries: 4,
            max_source_bytes: 512 * 1024,
            max_sources: 64,
            max_retained_cost: 8 * 1024 * 1024,
        }
    }
}
impl CacheLimits {
    fn validate(self) -> Result<Self, Error> {
        if self.entries == 0
            || self.entries > 16
            || self.max_source_bytes == 0
            || self.max_source_bytes > 4 * 1024 * 1024
            || self.max_sources == 0
            || self.max_sources > 256
            || self.max_retained_cost == 0
            || self.max_retained_cost > 64 * 1024 * 1024
        {
            return Err(Error::InvalidLimits);
        }
        Ok(self)
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub bypasses: u64,
    pub evictions: u64,
    pub parsed_source_bytes: u64,
    pub reused_source_bytes: u64,
    pub entries: usize,
    pub retained_source_bytes: usize,
    pub retained_cost: usize,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum SourceKind {
    Embedded,
    Linked,
    External,
}
struct SourceRef<'a> {
    kind: SourceKind,
    text: Cow<'a, str>,
}
struct SourceOwned {
    kind: SourceKind,
    text: String,
}
struct Scan<'a> {
    sources: Vec<SourceRef<'a>>,
    bytes: usize,
    budget: Budget,
}
/// Scan the same eligible embedded nodes/attributes and ordered external
/// sources as the reference preparation. No parser invocation on a hit.
/// If cache admission caps are exceeded, use the reference path directly.
fn scan_sources<'a>(
    doc: &'a Document,
    linked: &'a [LinkedStylesheet<'a>],
    extra: &'a [&'a str],
    limits: Limits,
    cache: CacheLimits,
    cancel: Option<&CancelToken>,
) -> Result<Option<Scan<'a>>, Error> {
    let mut budget = Budget::with_cancel(limits, cancel)?;
    let mut sources = Vec::new();
    let mut bytes = 0usize;
    let mut linked = linked.iter().peekable();
    for (i, node) in doc.nodes().iter().enumerate() {
        budget.work(1)?;
        if linked
            .peek()
            .is_some_and(|item| item.node.index() as usize == i)
        {
            let text = linked.next().expect("validated ordered link").text;
            if sources.len() >= cache.max_sources
                || text.len() > cache.max_source_bytes.saturating_sub(bytes)
                || text.len() > limits.max_source_bytes.saturating_sub(bytes)
            {
                return Ok(None);
            }
            bytes += text.len();
            sources.push(SourceRef {
                kind: SourceKind::Linked,
                text: Cow::Borrowed(text),
            });
        }
        if let NodeKind::Element { name, attributes } = &node.kind
            && name == "style"
        {
            let css_type = selectors::attribute(attributes, "type", &mut budget)?
                .unwrap_or("")
                .trim();
            let media = selectors::attribute(attributes, "media", &mut budget)?
                .unwrap_or("")
                .trim();
            let disabled = selectors::attribute(attributes, "disabled", &mut budget)?.is_some();
            if disabled
                || (!css_type.is_empty() && !css_type.eq_ignore_ascii_case("text/css"))
                || (!media.is_empty()
                    && !media.eq_ignore_ascii_case("all")
                    && !media.eq_ignore_ascii_case("screen"))
            {
                budget.stats.skipped_style_elements += 1;
                continue;
            }
            if sources.len() >= cache.max_sources {
                return Ok(None);
            }
            let id = NodeId::from_index(i as u32).unwrap();
            let mut size = 0usize;
            let mut pieces = 0;
            let mut only = "";
            for child in doc.children(id) {
                budget.check_cancel()?;
                if let Some(NodeKind::Text(s)) = doc.node(child).map(|n| &n.kind) {
                    size = size
                        .checked_add(s.len())
                        .ok_or(Error::Limit("source bytes"))?;
                    if size > cache.max_source_bytes.saturating_sub(bytes)
                        || size > limits.max_source_bytes.saturating_sub(bytes)
                    {
                        return Ok(None);
                    }
                    pieces += 1;
                    only = s;
                }
            }
            let text = if pieces <= 1 {
                Cow::Borrowed(only)
            } else {
                let mut text = String::with_capacity(size);
                for child in doc.children(id) {
                    budget.check_cancel()?;
                    if let Some(NodeKind::Text(s)) = doc.node(child).map(|n| &n.kind) {
                        text.push_str(s)
                    }
                }
                Cow::Owned(text)
            };
            bytes += size;
            sources.push(SourceRef {
                kind: SourceKind::Embedded,
                text,
            });
        }
    }
    for text in extra {
        budget.work(1)?;
        if sources.len() >= cache.max_sources
            || text.len() > cache.max_source_bytes.saturating_sub(bytes)
            || text.len() > limits.max_source_bytes.saturating_sub(bytes)
        {
            return Ok(None);
        }
        bytes += text.len();
        sources.push(SourceRef {
            kind: SourceKind::External,
            text: Cow::Borrowed(*text),
        });
    }
    if sources.is_empty() || bytes == 0 {
        return Ok(None);
    }
    Ok(Some(Scan {
        sources,
        bytes,
        budget,
    }))
}
struct Prepared {
    sheet: Sheet,
    pool: Pool,
    parse_stats: Stats,
}
struct CacheEntry {
    scope: CacheScope,
    limits: Limits,
    viewport: Option<MediaViewport>,
    sources: Vec<SourceOwned>,
    source_bytes: usize,
    weight: usize,
    prepared: Prepared,
}
impl CacheEntry {
    fn matches(
        &self,
        scope: &CacheScope,
        limits: Limits,
        viewport: Option<MediaViewport>,
        scan: &Scan<'_>,
    ) -> bool {
        self.scope == *scope
            && self.limits == limits
            && self.viewport == viewport
            && self.source_bytes == scan.bytes
            && self.sources.len() == scan.sources.len()
            && self
                .sources
                .iter()
                .zip(&scan.sources)
                .all(|(a, b)| a.kind == b.kind && a.text == b.text.as_ref())
    }
}
fn retained_cost(
    sheet: &Sheet,
    pool: &Pool,
    source_bytes: usize,
    source_count: usize,
    scope_bytes: usize,
) -> usize {
    use std::mem::size_of;
    let mut weight = 4096usize
        .saturating_add(source_bytes)
        .saturating_add(scope_bytes)
        .saturating_add(source_count.saturating_mul(size_of::<SourceOwned>()))
        .saturating_add(
            sheet
                .rules
                .capacity()
                .saturating_mul(size_of::<Vec<Declaration>>()),
        )
        .saturating_add(
            sheet
                .indexed
                .capacity()
                .saturating_mul(size_of::<Indexed>()),
        )
        .saturating_add(
            sheet
                .universal
                .capacity()
                .saturating_mul(size_of::<usize>()),
        );
    for rule in &sheet.rules {
        weight = weight.saturating_add(rule.capacity().saturating_mul(size_of::<Declaration>()));
    }
    for item in &sheet.indexed {
        weight = weight.saturating_add(item.selector.retained_dynamic_bytes());
    }
    for map in [&sheet.tags, &sheet.ids, &sheet.classes] {
        for (k, v) in map {
            weight = weight
                .saturating_add(128)
                .saturating_add(k.capacity())
                .saturating_add(v.capacity().saturating_mul(size_of::<usize>()));
        }
    }
    weight
        .saturating_add(pool.bytes)
        .saturating_add(pool.values.capacity().saturating_mul(size_of::<Arc<str>>()))
        .saturating_add(pool.index.len().saturating_mul(128))
}
/// Explicit context for a cache request. A context-free sheet cannot satisfy a
/// viewport-aware request, even with identical author bytes and scope.
#[derive(Clone, Copy)]
pub struct CacheOptions<'a> {
    pub limits: Limits,
    pub viewport: Option<MediaViewport>,
    pub cancel: Option<&'a CancelToken>,
}

/// Bounded, opt-in, per-host in-memory LRU of the actual indexed author sheet
/// and interned values. Exact ordered raw source and scope identity, no global
/// sharing; inline style, DOM matching, inheritance and final intern table
/// always recompute via the same reference cascade.
pub struct AuthorSheetCache {
    limits: CacheLimits,
    entries: VecDeque<CacheEntry>,
    stats: CacheStats,
}
impl Default for AuthorSheetCache {
    fn default() -> Self {
        Self::new(CacheLimits::default()).expect("valid default CSS cache limits")
    }
}
impl AuthorSheetCache {
    pub fn new(limits: CacheLimits) -> Result<Self, Error> {
        Ok(Self {
            limits: limits.validate()?,
            entries: VecDeque::new(),
            stats: CacheStats::default(),
        })
    }
    pub fn stats(&self) -> CacheStats {
        self.stats
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.stats.entries = 0;
        self.stats.retained_cost = 0;
        self.stats.retained_source_bytes = 0;
    }
    fn insert(&mut self, entry: CacheEntry) {
        if entry.weight > self.limits.max_retained_cost
            || entry.source_bytes > self.limits.max_source_bytes
        {
            return;
        }
        while self.entries.len() >= self.limits.entries
            || self.stats.retained_cost.saturating_add(entry.weight) > self.limits.max_retained_cost
            || self
                .stats
                .retained_source_bytes
                .saturating_add(entry.source_bytes)
                > self.limits.max_source_bytes
        {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.stats.retained_cost -= old.weight;
            self.stats.retained_source_bytes -= old.source_bytes;
            self.stats.evictions = self.stats.evictions.saturating_add(1);
        }
        self.stats.retained_cost += entry.weight;
        self.stats.retained_source_bytes += entry.source_bytes;
        self.entries.push_back(entry);
        self.stats.entries = self.entries.len();
    }
    pub fn compute(
        &mut self,
        scope: &CacheScope,
        doc: &Document,
        extra: &[&str],
        limits: Limits,
        cancel: Option<&CancelToken>,
    ) -> Result<StyleTable, Error> {
        self.compute_linked(scope, doc, &[], extra, limits, cancel)
    }
    pub fn compute_linked(
        &mut self,
        scope: &CacheScope,
        doc: &Document,
        linked: &[LinkedStylesheet<'_>],
        extra: &[&str],
        limits: Limits,
        cancel: Option<&CancelToken>,
    ) -> Result<StyleTable, Error> {
        self.compute_linked_with_options(
            scope,
            doc,
            linked,
            extra,
            CacheOptions {
                limits,
                viewport: None,
                cancel,
            },
        )
    }
    pub fn compute_with_options(
        &mut self,
        scope: &CacheScope,
        doc: &Document,
        extra: &[&str],
        options: CacheOptions<'_>,
    ) -> Result<StyleTable, Error> {
        self.compute_linked_with_options(scope, doc, &[], extra, options)
    }
    pub fn compute_linked_with_options(
        &mut self,
        scope: &CacheScope,
        doc: &Document,
        linked: &[LinkedStylesheet<'_>],
        extra: &[&str],
        options: CacheOptions<'_>,
    ) -> Result<StyleTable, Error> {
        let CacheOptions {
            limits,
            viewport,
            cancel,
        } = options;
        validate_linked(doc, linked)?;
        if viewport.is_some_and(|v| !v.valid()) {
            return Err(Error::InvalidLimits);
        }
        let scan = match scan_sources(doc, linked, extra, limits, self.limits, cancel) {
            Ok(Some(scan)) => scan,
            Ok(None) | Err(Error::Limit(_)) => {
                self.stats.bypasses = self.stats.bypasses.saturating_add(1);
                return compute_internal(doc, linked, extra, limits, cancel, viewport);
            }
            Err(e) => return Err(e),
        };
        if let Some(index) = self
            .entries
            .iter()
            .position(|e| e.matches(scope, limits, viewport, &scan))
        {
            let entry = self.entries.remove(index).expect("located CSS cache entry");
            self.stats.hits = self.stats.hits.saturating_add(1);
            self.stats.reused_source_bytes = self
                .stats
                .reused_source_bytes
                .saturating_add(scan.bytes as u64);
            let mut budget = scan.budget;
            budget.viewport = viewport;
            let scan_work = budget.stats.match_work;
            let skipped = budget.stats.skipped_style_elements;
            budget.stats = entry.prepared.parse_stats;
            // Charge all original parse counters and work even when CPU parse
            // is reused. Same limits and outcome as the reference cascade.
            budget.stats.skipped_style_elements += skipped;
            let result = budget.work(scan_work).and_then(|_| {
                finish(
                    doc,
                    &entry.prepared.sheet,
                    entry.prepared.pool.clone(),
                    budget,
                )
            });
            self.entries.push_back(entry);
            return result;
        }
        self.stats.misses = self.stats.misses.saturating_add(1);
        let (sheet, pool, budget) = prepare(doc, linked, extra, limits, cancel, viewport)?;
        self.stats.parsed_source_bytes = self
            .stats
            .parsed_source_bytes
            .saturating_add(budget.stats.source_bytes as u64);
        let mut parse_stats = budget.stats;
        let (Some(parse_work), Some(parse_skipped)) = (
            parse_stats
                .match_work
                .checked_sub(scan.budget.stats.match_work),
            parse_stats
                .skipped_style_elements
                .checked_sub(scan.budget.stats.skipped_style_elements),
        ) else {
            return finish(doc, &sheet, pool, budget);
        };
        parse_stats.match_work = parse_work;
        parse_stats.skipped_style_elements = parse_skipped;
        let weight = retained_cost(&sheet, &pool, scan.bytes, scan.sources.len(), scope.bytes());
        if weight > self.limits.max_retained_cost {
            return finish(doc, &sheet, pool, budget);
        }
        let result = finish(doc, &sheet, pool.clone(), budget)?;
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(Error::Cancelled);
        }
        let sources = scan
            .sources
            .into_iter()
            .map(|s| SourceOwned {
                kind: s.kind,
                text: s.text.into_owned(),
            })
            .collect();
        self.insert(CacheEntry {
            scope: scope.clone(),
            limits,
            viewport,
            sources,
            source_bytes: scan.bytes,
            weight,
            prepared: Prepared {
                sheet,
                pool,
                parse_stats,
            },
        });
        Ok(result)
    }
}

#[cfg(test)]
mod transparent_mix_tests {
    use super::*;
    use crate::{html, layout};

    fn document(source: &str) -> Document {
        html::parse(source.as_bytes(), html::Limits::default(), html::ScanMode::Scalar).unwrap()
    }

    fn id(doc: &Document, name: &str) -> NodeId {
        let index = doc.nodes().iter().position(|node| {
            matches!(&node.kind, NodeKind::Element { attributes, .. }
                if attributes.iter().any(|a| a.name == "id" && a.value == name))
        }).unwrap();
        NodeId::from_index(index as u32).unwrap()
    }

    #[test]
    fn actual_transparent_tokens_reach_painted_border_and_fill_with_cache_parity() {
        let doc = document("<style>:root{--foreground:#09090b;--green:#00cc92;--line:color-mix(in oklab,var(--foreground) 11%,transparent)}body{margin:0}.box{width:120px;height:40px;border:1px solid red;border-color:var(--line);background:color-mix(in oklab,var(--green) 14%,transparent)}.fixed{background:color-mix(in srgb,#102030 82%,transparent)}</style><div class=box id=box>Box</div><div class=fixed id=fixed>Fixed</div>");
        let scope = CacheScope::new("local:mix", "local:mix", "approved").unwrap();
        let mut cache = AuthorSheetCache::default();
        for width in [411, 620, 731] {
            let viewport = MediaViewport { width, height: 587 };
            let reference = compute_with_viewport(&doc, &[], Limits::default(), viewport).unwrap();
            let options = || CacheOptions { limits: Limits::default(), viewport: Some(viewport), cancel: None };
            let _ = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let cached = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            for style in [&reference, &cached] {
                let box_id = id(&doc, "box");
                for p in [Property::BorderTopColor, Property::BorderRightColor, Property::BorderBottomColor, Property::BorderLeftColor] {
                    assert_eq!(style.get(box_id, p), Some("#09090b1c"));
                }
                assert_eq!(style.get(box_id, Property::BackgroundColor), Some("#00cc9224"));
                assert_eq!(style.get(id(&doc, "fixed"), Property::BackgroundColor), Some("#102030d1"));
                let list = layout::layout(&doc, style, layout::Viewport { width, height: 587 }, layout::Limits::default()).unwrap();
                for color in [layout::Color(9, 9, 11, 28), layout::Color(0, 204, 146, 36)] {
                    assert!(list.commands().iter().any(|c| c.node == box_id && c.kind == layout::DrawKind::Fill(color)));
                }
            }
        }
        assert_eq!(cache.stats().hits, 3);
    }

    #[test]
    fn actual_company_srgb_notice_paints_light_and_dark_with_cached_gutter() {
        let doc = document("<style>:root{--sc-green:#00cc92;--background:#fff;--gutter:clamp(16px,4vw,32px)}*{box-sizing:border-box}body{margin:0}.issue-notice{display:flex;align-items:center;justify-content:center;gap:12px;padding:12px var(--gutter);min-height:48px;background:color-mix(in srgb,var(--sc-green) 9%,var(--background))}.dark{--background:#09090b}</style><div class=issue-notice id=light>Light</div><div class='issue-notice dark' id=dark>Dark</div>");
        let scope = CacheScope::new("local:srgb", "local:srgb", "approved").unwrap();
        let mut cache = AuthorSheetCache::default();
        for (width, gutter) in [(360, 16), (411, 16), (620, 25), (1000, 32)] {
            let viewport = MediaViewport { width, height: 587 };
            let reference = compute_with_viewport(&doc, &[], Limits::default(), viewport).unwrap();
            let options = || CacheOptions { limits: Limits::default(), viewport: Some(viewport), cancel: None };
            let _ = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let cached = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let literal_doc = document(&format!("<style>*{{box-sizing:border-box}}body{{margin:0}}.issue-notice{{display:flex;align-items:center;justify-content:center;gap:12px;padding:12px {gutter}px;min-height:48px;background:#e8faf5}}.dark{{background:#081b17}}</style><div class=issue-notice id=light>Light</div><div class='issue-notice dark' id=dark>Dark</div>"));
            let literal = compute_with_viewport(&literal_doc, &[], Limits::default(), viewport).unwrap();
            let v = layout::Viewport { width, height: 587 };
            let oracle = layout::layout(&literal_doc, &literal, v, layout::Limits::default()).unwrap();
            for style in [&reference, &cached] {
                assert_eq!(style.get(id(&doc, "light"), Property::BackgroundColor), Some("#e8faf5ff"));
                assert_eq!(style.get(id(&doc, "dark"), Property::BackgroundColor), Some("#081b17ff"));
                let list = layout::layout(&doc, style, v, layout::Limits::default()).unwrap();
                for (name, color) in [("light", layout::Color(232,250,245,255)), ("dark", layout::Color(8,27,23,255))] {
                    let fill = |list: &layout::DisplayList, node: NodeId| {
                        list.commands().iter().find(|c| c.node == node && c.kind == layout::DrawKind::Fill(color)).unwrap().rect
                    };
                    let r = fill(&list, id(&doc, name));
                    assert_eq!(r, fill(&oracle, id(&literal_doc, name)));
                    assert_eq!((r.x, r.width), (0, width));
                    assert!(r.height >= 48);
                    let text = list.commands().iter().find(|c| matches!(c.kind, layout::DrawKind::Text {content,..} if list.text(content).is_some_and(|s| s.eq_ignore_ascii_case(name)))).unwrap();
                    assert!(text.rect.x >= gutter as i32);
                }
            }
            let limited = Limits { max_match_work: reference.stats().match_work - 1, ..Limits::default() };
            assert!(matches!(compute_with_viewport(&doc, &[], limited, viewport), Err(Error::Limit("selector/cascade work"))));
        }
        assert_eq!(cache.stats().hits, 4);
    }

    #[test]
    fn srgb_mix_premultiplied_endpoints_and_prior_unsupported_behaviors() {
        assert_eq!(mixed_srgb("#ff000080", "#0000ff40", 50).as_deref(), Some("#aa005560"));
        assert_eq!(mixed_srgb("#123", "#abc", 33).as_deref(), Some("#78899aff"));
        assert_eq!(mixed_srgb("#ff000080", "#0000ff40", 0).as_deref(), Some("#0000ff40"));
        assert_eq!(mixed_srgb("#ff000080", "#0000ff40", 100).as_deref(), Some("#ff000080"));
        assert_eq!(mixed_srgb("#ff000001", "#00000000", 1).as_deref(), Some("#00000000"));
        assert!(mixed_srgb("#123", "#fff", 101).is_none());
        let doc = document("<style>:root{--First:#ff000080;--Second:#0000ff40;--loop:color-mix(in srgb,var(--loop) 50%,#fff);--wrong:url(secret);--mix:color-mix(in srgb,var(--First) 50%,var(--Second))}#a{background:var(--mix)}#b{background:color-mix(in srgb,#fff 0%,var(--Second))}#c{background:var(--loop,red)}#d{background-color:blue;background-color:color-mix(in srgb,#123 50%,var(--absent))}#e{background-color:blue;background-color:color-mix(in srgb,#123 50%,var(--wrong))}#f{background:blue;background:color-mix(in oklab,#123 50%,#abc)}#g{background:blue;background:color-mix(in srgb,#123 50%,url(secret))}#h{background:blue;background:color-mix(in srgb,#123 50%,#abc 20%)}#i{background:blue;background:color-mix(in srgb,#123 101%,#abc)}#j{background:blue;background:color-mix(in srgb,#123 50%,var(--Second,#fff))}#k{background:color-mix(in srgb,#123 50%,#abc);background-color:green!important}#l{background:blue;background:linear-gradient(red,color-mix(in srgb,#123 50%,#abc))}</style><p id=a>A</p><p id=b>B</p><p id=c>C</p><p id=d>D</p><p id=e>E</p><p id=f>F</p><p id=g>G</p><p id=h>H</p><p id=i>I</p><p id=j>J</p><p id=k>K</p><p id=l>L</p>");
        let style = compute(&doc, &[], Limits::default()).unwrap();
        for (name, value) in [
            ("a", "#aa005560"), ("b", "#0000ff40"), ("c", "red"),
            ("d", "transparent"), ("e", "transparent"), ("f", "blue"),
            ("g", "blue"), ("h", "blue"), ("i", "blue"), ("j", "blue"),
            ("k", "green"), ("l", "blue"),
        ] {
            assert_eq!(style.get(id(&doc, name), Property::BackgroundColor), Some(value), "{name}");
        }
    }

    #[test]
    fn transparent_mix_alpha_endpoints_cycles_and_prior_unsupported_behavior() {
        let doc = document("<style>:root{--Base:#10203080;--loop:color-mix(in oklab,var(--loop) 50%,transparent);--missing:color-mix(in srgb,var(--absent) 50%,transparent)}#a{background:color-mix(in oklab,var(--Base) 50%,transparent)}#b{background:color-mix(in oklab,#123 0%,transparent)}#c{background:color-mix(in srgb,#1234 100%,transparent)}#d{background:var(--loop,red)}#e{background:var(--missing,blue)}#f{background:blue;background:color-mix(in oklab,#123 50%,red)}#g{background:blue;background:color-mix(in srgb,#123 101%,transparent)}#h{background:blue;background:color-mix(in srgb,url(secret) 50%,transparent)}#i{background-color:blue;background-color:color-mix(in srgb,var(--unknown) 50%,transparent)}#j{background:blue;background:color-mix(in srgb,var(Bad) 50%,transparent)}#k{background:blue;background:color-mix(in srgb,var(--Base,#fff) 50%,transparent)}</style><p id=a>A</p><p id=b>B</p><p id=c>C</p><p id=d>D</p><p id=e>E</p><p id=f>F</p><p id=g>G</p><p id=h>H</p><p id=i>I</p><p id=j>J</p><p id=k>K</p>");
        let style = compute(&doc, &[], Limits::default()).unwrap();
        for (name, value) in [
            ("a", "#10203040"), ("b", "#00000000"), ("c", "#11223344"),
            ("d", "red"), ("e", "blue"), ("f", "blue"), ("g", "blue"),
            ("h", "blue"), ("i", "transparent"), ("j", "blue"), ("k", "blue"),
        ] {
            assert_eq!(style.get(id(&doc, name), Property::BackgroundColor), Some(value), "{name}");
        }
    }
}

#[cfg(test)]
mod compound_border_variable_tests {
    use super::*;
    use crate::{html, layout};

    fn document(source: &str) -> Document {
        html::parse(source.as_bytes(), html::Limits::default(), html::ScanMode::Scalar).unwrap()
    }
    fn id(doc: &Document, name: &str) -> NodeId {
        let index = doc.nodes().iter().position(|node| {
            matches!(&node.kind, NodeKind::Element { attributes, .. }
                if attributes.iter().any(|a| a.name == "id" && a.value == name))
        }).unwrap();
        NodeId::from_index(index as u32).unwrap()
    }
    fn top<'a>(style: &'a StyleTable, doc: &Document, name: &str) -> [&'a str; 3] {
        let node = id(doc, name);
        [Property::BorderTopWidth, Property::BorderTopStyle, Property::BorderTopColor]
            .map(|p| style.get(node, p).unwrap())
    }

    #[test]
    fn actual_company_border_variable_shorthand_paints_geometry_and_cache() {
        let doc = document("<style>:root{--foreground:#09090b;--line:color-mix(in oklab,var(--foreground) 11%,transparent);--line-strong:color-mix(in oklab,var(--foreground) 22%,transparent)}body{margin:0}.card{width:120px;height:40px;box-sizing:border-box;border:1px solid var(--line);background:#fff}.row{width:120px;height:40px;border-bottom:1px solid var(--line-strong)}</style><div class=card id=card>Card</div><div class=row id=row>Row</div><a id=next href='/next' style='display:block'>Next</a>");
        let scope = CacheScope::new("local:border", "local:border", "approved").unwrap();
        let mut cache = AuthorSheetCache::default();
        for width in [411, 620, 731] {
            let viewport = MediaViewport { width, height: 587 };
            let reference = compute_with_viewport(&doc, &[], Limits::default(), viewport).unwrap();
            let options = || CacheOptions { limits: Limits::default(), viewport: Some(viewport), cancel: None };
            let _ = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let cached = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            for style in [&reference, &cached] {
                assert_eq!(top(style, &doc, "card"), ["1px", "solid", "#09090b1c"]);
                let card = id(&doc, "card");
                for side in [
                    [Property::BorderRightWidth, Property::BorderRightStyle, Property::BorderRightColor],
                    [Property::BorderBottomWidth, Property::BorderBottomStyle, Property::BorderBottomColor],
                    [Property::BorderLeftWidth, Property::BorderLeftStyle, Property::BorderLeftColor],
                ] {
                    assert_eq!(side.map(|p| style.get(card, p).unwrap()), ["1px", "solid", "#09090b1c"]);
                }
                let row = id(&doc, "row");
                assert_eq!(style.get(row, Property::BorderBottomWidth), Some("1px"));
                assert_eq!(style.get(row, Property::BorderBottomStyle), Some("solid"));
                assert_eq!(style.get(row, Property::BorderBottomColor), Some("#09090b38"));
                assert_eq!(style.get(row, Property::BorderTopStyle), Some("none"));
                let list = layout::layout(&doc, style, layout::Viewport { width, height: 587 }, layout::Limits::default()).unwrap();
                let rect = |x, y, width, height| layout::Rect { x, y, width, height };
                let card_border = list.commands().iter().filter(|c| {
                    c.node == card && c.kind == layout::DrawKind::Fill(layout::Color(9, 9, 11, 28))
                }).map(|c| c.rect).collect::<Vec<_>>();
                assert_eq!(card_border, [rect(0,0,120,1), rect(119,0,1,40), rect(0,39,120,1), rect(0,0,1,40)]);
                assert!(list.commands().iter().any(|c| c.node == row
                    && c.kind == layout::DrawKind::Fill(layout::Color(9,9,11,56)) && c.rect == rect(0,80,120,1)));
                let card_text = list.commands().iter().find(|c| matches!(c.kind, layout::DrawKind::Text {content,..} if list.text(content) == Some("Card"))).unwrap();
                assert_eq!((card_text.rect.x, card_text.rect.y), (1,1));
                let next = list.commands().iter().find(|c| matches!(c.kind, layout::DrawKind::Text {content,..} if list.text(content) == Some("Next"))).unwrap();
                assert_eq!(next.rect.y, 81);
                let hit = list.hit_test(layout::Scroll::default(), next.rect.x + 1, next.rect.y + 1).unwrap();
                assert_eq!(hit.command.node, next.node);
            }
            let limited = Limits { max_match_work: reference.stats().match_work - 1, ..Limits::default() };
            assert!(matches!(compute_with_viewport(&doc, &[], limited, viewport), Err(Error::Limit("selector/cascade work"))));
        }
        assert_eq!(cache.stats().hits, 3);
    }

    #[test]
    fn compound_deferred_border_winners_fail_atomically_without_raw_longhand_inference() {
        let doc = document("<style>:root{--Line:#09090b1c;--Loop:var(--Loop);--Bad:url(secret)}#a{color:green;border:2px solid red;border:1px solid var(--missing)}#b{color:green;border:2px solid red;border:1px solid var(--Loop);border-top-width:5px!important}#c{border:1px solid var(--Line);border-top-color:blue}#d{border:1px solid var(--Line)!important;border-top-color:blue}#e{border:2px solid blue;border:1px solid var(Bad)}#f{border:2px solid blue;border:solid 1px var(--Line)}#g{border:2px solid blue;border:1px solid var(--Line,#fff)}#h{color:green;border:2px solid red;border:1px solid var(--Bad)}#i{border-top-width:2px;border-top-width:1px solid var(--Line)}#j{color:green;border-top:1px solid var(--Line);border-bottom:1px solid var(--line)}</style><div id=a>A</div><div id=b>B</div><div id=c>C</div><div id=d>D</div><div id=e>E</div><div id=f>F</div><div id=g>G</div><div id=h>H</div><div id=i>I</div><div id=j>J</div>");
        let style = compute(&doc, &[], Limits::default()).unwrap();
        for (name, expected) in [
            ("a", ["medium", "none", "green"]),
            ("b", ["5px", "none", "green"]),
            ("c", ["1px", "solid", "blue"]),
            ("d", ["1px", "solid", "#09090b1c"]),
            ("e", ["2px", "solid", "blue"]),
            ("f", ["2px", "solid", "blue"]),
            ("g", ["2px", "solid", "blue"]),
            ("h", ["medium", "none", "green"]),
            ("i", ["medium", "none", "black"]),
            ("j", ["1px", "solid", "#09090b1c"]),
        ] {
            assert_eq!(top(&style, &doc, name), expected, "{name}");
        }
        let j = id(&doc, "j");
        assert_eq!(style.get(j, Property::BorderBottomWidth), Some("medium"));
        assert_eq!(style.get(j, Property::BorderBottomStyle), Some("none"));
        assert_eq!(style.get(j, Property::BorderBottomColor), Some("green"));
    }
}

#[cfg(test)]
mod compound_padding_variable_tests {
    use super::*;
    use crate::{html, layout};

    fn document(source: &str) -> Document {
        html::parse(
            source.as_bytes(),
            html::Limits::default(),
            html::ScanMode::Scalar,
        )
        .unwrap()
    }

    fn id(doc: &Document, name: &str) -> NodeId {
        let index = doc
            .nodes()
            .iter()
            .position(|node| {
                matches!(&node.kind, NodeKind::Element { attributes, .. }
                    if attributes.iter().any(|a| a.name == "id" && a.value == name))
            })
            .unwrap();
        NodeId::from_index(index as u32).unwrap()
    }

    fn sides<'a>(style: &'a StyleTable, doc: &Document, name: &str) -> [&'a str; 4] {
        let node = id(doc, name);
        [
            Property::PaddingTop,
            Property::PaddingRight,
            Property::PaddingBottom,
            Property::PaddingLeft,
        ]
        .map(|p| style.get(node, p).unwrap())
    }

    #[test]
    fn actual_company_gutter_and_hero_inset_match_explicit_length_layout() {
        let source = "<style>:root{--gutter:clamp(16px,4vw,32px)}*{box-sizing:border-box}body{margin:0}.wrap{margin:0 auto;padding:0 var(--gutter);display:flex}.wrap a{display:block;width:40px;height:20px;background:#123456}.hero{padding:16px var(--gutter) 0}.hero-panel{height:40px;background:#123456;border-radius:20px}.issue-notice{display:block;padding:12px var(--gutter);background:#abcdef}@media(max-width:520px){.hero{padding-top:10px}}</style><div class=wrap id=wrap><a id=nav href='/nav'>Nav</a></div><div class=issue-notice id=notice>Notice</div><section class=hero id=hero><div class=hero-panel id=panel>Hero</div></section>";
        let doc = document(source);
        let reference_doc = document(&source.replace("var(--gutter)", "clamp(16px,4vw,32px)"));
        let scope = CacheScope::new("local:padding", "local:padding", "approved").unwrap();
        let mut cache = AuthorSheetCache::default();
        for (width, gutter, top) in [(360, 16, 10), (411, 16, 10), (620, 25, 16), (1000, 32, 16)] {
            let viewport = MediaViewport { width, height: 587 };
            let style = compute_with_viewport(&doc, &[], Limits::default(), viewport).unwrap();
            let options = || CacheOptions { limits: Limits::default(), viewport: Some(viewport), cancel: None };
            let _ = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let cached = cache.compute_with_options(&scope, &doc, &[], options()).unwrap();
            let reference = compute_with_viewport(&reference_doc, &[], Limits::default(), viewport).unwrap();
            for name in ["hero", "wrap", "notice"] {
                assert_eq!(sides(&style, &doc, name), sides(&reference, &reference_doc, name));
                assert_eq!(sides(&cached, &doc, name), sides(&style, &doc, name));
            }
            assert_eq!(style.get(id(&doc, "hero"), Property::PaddingTop), Some(if top == 10 { "10px" } else { "16px" }));
            let v = layout::Viewport { width, height: 587 };
            let list = layout::layout(&doc, &style, v, layout::Limits::default()).unwrap();
            let expected = layout::layout(&reference_doc, &reference, v, layout::Limits::default()).unwrap();
            for name in ["nav", "panel"] {
                let fill = |list: &layout::DisplayList, node: NodeId| {
                    list.commands().iter().find(|c| {
                        c.node == node && c.kind == layout::DrawKind::Fill(layout::Color(18, 52, 86, 255))
                    }).unwrap().rect
                };
                let actual = fill(&list, id(&doc, name));
                assert_eq!(actual, fill(&expected, id(&reference_doc, name)));
                assert_eq!(actual.x, gutter as i32);
                if name == "panel" {
                    assert_eq!(actual.width, width - gutter * 2);
                }
            }
            let limited = Limits { max_match_work: style.stats().match_work - 1, ..Limits::default() };
            assert!(matches!(compute_with_viewport(&doc, &[], limited, viewport), Err(Error::Limit("selector/cascade work"))));
        }
        assert_eq!(cache.stats().hits, 4);
    }

    #[test]
    fn compound_padding_resolves_as_one_declaration_without_resetting_independent_winners() {
        let doc = document("<style>:root{--G:16px;--Loop:var(--Loop);--Bad:url(secret);--multi:1px 2px;--late:1px -2px}#a{padding:9px;padding:12px var(--G)}#b{padding:9px;padding:12px var(--missing);padding-top:3px!important}#c{padding:9px;padding:12px var(--Loop)}#d{padding:9px;padding:12px var(--Bad)}#e{padding:9px;padding:12px var(--multi)}#f{padding:9px;padding:12px var(Bad)}#g{padding:9px;padding:12px var(--G,1px)}#h{padding:9px;padding:12px var(--G) 0;padding-left:4px}#i{padding:9px;padding:12px var(--g)}#j{padding-top:9px;padding-top:12px var(--G)}#k{padding:12px var(--G)!important;padding-left:3px}#l{padding:12px var(--missing,2px 3px)}#m{padding:12px var(--multi) 4px}#n{padding:9px;padding:12px var(--missing,2px 3px 4px 5px)}#o{padding:9px;padding:12px var(--Loop,5px)}#p{padding:9px;padding:12px var(--late);padding-right:7px!important}#q{padding:9px;padding:12px var(--Bad,5px)}</style><div id=a>A</div><div id=b>B</div><div id=c>C</div><div id=d>D</div><div id=e>E</div><div id=f>F</div><div id=g>G</div><div id=h>H</div><div id=i>I</div><div id=j>J</div><div id=k>K</div><div id=l>L</div><div id=m>M</div><div id=n>N</div><div id=o>O</div><div id=p>P</div><div id=q>Q</div>");
        let style = compute(&doc, &[], Limits::default()).unwrap();
        for (name, expected) in [
            ("a", ["12px", "16px", "12px", "16px"]),
            ("b", ["3px", "0px", "0px", "0px"]),
            ("c", ["0px"; 4]),
            ("d", ["0px"; 4]),
            ("e", ["12px", "1px", "2px", "1px"]),
            ("f", ["9px"; 4]),
            ("g", ["12px", "16px", "12px", "16px"]),
            ("h", ["12px", "16px", "0", "4px"]),
            ("i", ["0px"; 4]),
            ("j", ["0px"; 4]),
            ("k", ["12px", "16px", "12px", "16px"]),
            ("l", ["12px", "2px", "3px", "2px"]),
            ("m", ["12px", "1px", "2px", "4px"]),
            ("n", ["0px"; 4]),
            ("o", ["12px", "5px", "12px", "5px"]),
            ("p", ["0px", "7px", "0px", "0px"]),
            ("q", ["0px"; 4]),
        ] {
            assert_eq!(sides(&style, &doc, name), expected, "{name}");
        }
    }
}
