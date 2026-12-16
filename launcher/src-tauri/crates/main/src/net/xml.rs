//! XML read into the shape fast-xml-parser 4 gives (`new XMLParser(options).parse(text)`), as far as
//! `@xmcl/nat-api` looks at it: an element with child elements (or, when attributes are kept, with
//! attributes) is an object keyed by tag name, a tag that repeats is an array, an element with only
//! text is that text, an empty one is "". Text is kept as it was written; [`Scalar`] is what the
//! package makes of it ("12" a number, "true" a boolean), which decides whether a value counts as
//! there and how it reads as part of an address.

use crate::js_regex::is_space;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Text(String),
    /// The keys in the order they were first seen: child tag names, "@_name" for attributes, "#text".
    Object(Vec<(String, Node)>),
    Array(Vec<Node>),
}

impl Node {
    /// `node[key]` of an object (undefined for a text or an array).
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Whether the value is truthy in JavaScript.
    pub fn truthy(&self) -> bool {
        match self {
            Node::Text(text) => match scalar(text) {
                Scalar::Text => !text.is_empty(),
                Scalar::Number(n) => n != 0.0 && !n.is_nan(),
                Scalar::Bool(b) => b,
            },
            _ => true,
        }
    }

    /// `String(node)`.
    pub fn js_string(&self) -> String {
        match self {
            Node::Text(text) => match scalar(text) {
                Scalar::Text => text.clone(),
                Scalar::Number(n) => ppo_common::js::number_to_string(n),
                Scalar::Bool(b) => b.to_string(),
            },
            Node::Object(_) => "[object Object]".to_string(),
            Node::Array(items) => items.iter().map(Node::js_string).collect::<Vec<_>>().join(","),
        }
    }

    /// `Array.isArray(item) ? item : [item]`.
    pub fn to_array(&self) -> Vec<&Node> {
        match self {
            Node::Array(items) => items.iter().collect(),
            other => vec![other],
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// What fast-xml-parser's `parseValue` makes of a tag's text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scalar {
    /// It stays the text.
    Text,
    Number(f64),
    Bool(bool),
}

/// `parseValue(text, true, { hex: true, leadingZeros: true, eNotation: true })`: "true" and "false",
/// and strnum 1.1.2's `toNumber`.
pub fn scalar(text: &str) -> Scalar {
    use ppo_common::js::{number_to_string, string_to_number};
    use regex::Regex;
    use std::sync::OnceLock;
    static HEX: OnceLock<Regex> = OnceLock::new();
    static E_NOTATION: OnceLock<Regex> = OnceLock::new();
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    let trimmed = js_trim(text);
    match trimmed {
        "true" => return Scalar::Bool(true),
        "false" => return Scalar::Bool(false),
        _ => {}
    }
    if text.is_empty() {
        return Scalar::Text;
    }
    if text == "0" {
        return Scalar::Number(0.0);
    }
    let hex = HEX.get_or_init(|| Regex::new(r"^[-+]?0x[a-fA-F0-9]+$").expect("a pattern"));
    if hex.is_match(trimmed) {
        // parseInt(trimmed, 16): the sign, "0x" only right at the start, then the digits.
        let (sign, digits) = match trimmed.strip_prefix('-') {
            Some(rest) => (-1.0, rest),
            None => (1.0, trimmed.strip_prefix('+').unwrap_or(trimmed)),
        };
        let digits = digits.strip_prefix("0x").unwrap_or(digits);
        let value = digits.chars().map_while(|c| c.to_digit(16)).fold(0.0, |n, digit| n * 16.0 + f64::from(digit));
        return Scalar::Number(sign * value);
    }
    if trimmed.contains(['e', 'E']) {
        let notation =
            E_NOTATION.get_or_init(|| Regex::new(r"^([-+])?(0*)([0-9]*(\.[0-9]*)?[eE][-+]?[0-9]+)$").expect("a pattern"));
        return match notation.captures(trimmed) {
            Some(m) => Scalar::Number(string_to_number(&format!("{}{}", m.get(1).map_or("", |s| s.as_str()), &m[3]))),
            None => Scalar::Text,
        };
    }
    let number = NUMBER.get_or_init(|| Regex::new(r"^([-+])?(0*)([0-9]*(\.[0-9]*)?)$").expect("a pattern"));
    let Some(m) = number.captures(trimmed) else { return Scalar::Text };
    let sign = m.get(1).map(|s| s.as_str());
    let leading_zeros = &m[2];
    let without_zeros = trim_zeros(&m[3]);
    if leading_zeros == text {
        return Scalar::Number(0.0);
    }
    let num = string_to_number(trimmed);
    let num_str = number_to_string(num);
    let kept = |is_number: bool| if is_number { Scalar::Number(num) } else { Scalar::Text };
    if num_str.contains(['e', 'E']) {
        return Scalar::Number(num);
    }
    if trimmed.contains('.') {
        return kept(
            (num_str == "0" && without_zeros.is_empty())
                || num_str == without_zeros
                || (sign.is_some() && num_str == format!("-{without_zeros}")),
        );
    }
    // (`sign + text` of no sign is "undefined" + text, which no number's text is.)
    let signed = |rest: &str| sign.is_some_and(|sign| format!("{sign}{rest}") == num_str);
    if leading_zeros.is_empty() {
        kept(trimmed == num_str || sign.is_some_and(|sign| trimmed == format!("{sign}{num_str}")))
    } else {
        kept(without_zeros == num_str || signed(&without_zeros))
    }
}

/// strnum's `trimZeros`.
fn trim_zeros(number: &str) -> String {
    if !number.contains('.') {
        return number.to_string();
    }
    let trimmed = number.trim_end_matches('0');
    if trimmed == "." {
        "0".to_string()
    } else if let Some(rest) = trimmed.strip_prefix('.') {
        format!("0.{rest}")
    } else if let Some(rest) = trimmed.strip_suffix('.') {
        rest.to_string()
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError(pub String);

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// The five entities the package replaces by default, `&amp;` last.
fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    text.replace("&apos;", "'").replace("&gt;", ">").replace("&lt;", "<").replace("&quot;", "\"").replace("&amp;", "&")
}

struct Element {
    name: String,
    attributes: Vec<(String, Node)>,
    children: Vec<Child>,
}

enum Child {
    Text(String),
    Element(Element),
}

fn compress(children: Vec<Child>) -> Vec<(String, Node)> {
    let mut object: Vec<(String, Node)> = Vec::new();
    let mut text: Option<String> = None;
    for child in children {
        match child {
            Child::Text(part) => match &mut text {
                Some(text) => text.push_str(&part),
                None => text = Some(part),
            },
            Child::Element(element) => {
                let mut value = compress(element.children);
                let node = if !element.attributes.is_empty() {
                    // Attributes come before the element's own keys.
                    let mut with_attributes = element.attributes;
                    with_attributes.append(&mut value);
                    Node::Object(with_attributes)
                } else if value.len() == 1 && value[0].0 == "#text" {
                    value.remove(0).1
                } else if value.is_empty() {
                    Node::Text(String::new())
                } else {
                    Node::Object(value)
                };
                match object.iter_mut().find(|(key, _)| *key == element.name) {
                    Some((_, Node::Array(items))) => items.push(node),
                    Some((_, existing)) => {
                        let first = std::mem::replace(existing, Node::Array(Vec::new()));
                        *existing = Node::Array(vec![first, node]);
                    }
                    None => object.push((element.name, node)),
                }
            }
        }
    }
    if let Some(text) = text {
        if !text.is_empty() {
            object.push(("#text".to_string(), Node::Text(text)));
        }
    }
    object
}

fn parse_attributes(text: &str, keep: bool) -> Vec<(String, Node)> {
    let mut out: Vec<(String, Node)> = Vec::new();
    if !keep {
        return out;
    }
    // ([^\s=]+)\s*(=\s*(['"])([\s\S]*?)\3)?
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if is_space(chars[i]) || chars[i] == '=' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !is_space(chars[i]) && chars[i] != '=' {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect();
        let mut j = i;
        while j < chars.len() && is_space(chars[j]) {
            j += 1;
        }
        if j < chars.len() && chars[j] == '=' {
            let mut k = j + 1;
            while k < chars.len() && is_space(chars[k]) {
                k += 1;
            }
            if k < chars.len() && (chars[k] == '"' || chars[k] == '\'') {
                if let Some(len) = chars[k + 1..].iter().position(|c| *c == chars[k]) {
                    let value: String = chars[k + 1..k + 1 + len].iter().collect();
                    let value = decode_entities(js_trim(&value));
                    if !out.iter().any(|(key, _)| key[2..] == name) {
                        out.push((format!("@_{name}"), Node::Text(value)));
                    }
                    i = k + 2 + len;
                    continue;
                }
            }
        }
        // A name without a value: not kept (allowBooleanAttributes is off).
    }
    out
}

/// `new XMLParser(keep_attributes ? { ignoreAttributes: false, parseAttributeValue: true } : {}).parse(text)`:
/// the document as an object whose keys are its top-level tags.
pub fn parse(text: &str, keep_attributes: bool) -> Result<Node, XmlError> {
    let mut stack: Vec<Element> = vec![Element { name: String::new(), attributes: Vec::new(), children: Vec::new() }];
    let mut text_data = String::new();
    let mut rest = text;
    fn save_text(stack: &mut [Element], text_data: &mut String) {
        let trimmed = js_trim(text_data);
        if !trimmed.is_empty() {
            let decoded = decode_entities(trimmed);
            stack.last_mut().expect("the document").children.push(Child::Text(decoded));
        }
        text_data.clear();
    }
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            text_data.push_str(rest);
            break;
        };
        text_data.push_str(&rest[..open]);
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or_else(|| XmlError("Closing Tag is not closed.".into()))?;
            save_text(&mut stack, &mut text_data);
            // The package closes the open element whatever name the closing tag has.
            if stack.len() < 2 {
                return Err(XmlError(format!("Unexpected closing tag '{}'", js_trim(&after[..end]))));
            }
            let element = stack.pop().expect("an element");
            stack.last_mut().expect("the document").children.push(Child::Element(element));
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            let end = after.find("?>").ok_or_else(|| XmlError("Pi Tag is not closed.".into()))?;
            save_text(&mut stack, &mut text_data);
            // (The declaration is a key of the document, "?xml", which nothing reads.)
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").ok_or_else(|| XmlError("Comment is not closed.".into()))?;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>").ok_or_else(|| XmlError("CDATA is not closed.".into()))?;
            save_text(&mut stack, &mut text_data);
            // A CDATA section's text is added as it is, neither trimmed nor decoded.
            if end > 0 {
                stack.last_mut().expect("the document").children.push(Child::Text(after[..end].to_string()));
            }
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<!") {
            // A DOCTYPE, with its internal subset if it has one.
            let mut depth = 0i32;
            let mut end = None;
            for (i, c) in after.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth <= 0 => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let end = end.ok_or_else(|| XmlError("Unclosed DOCTYPE".into()))?;
            rest = &after[end + 1..];
        } else {
            // An opening tag: up to the first `>` outside an attribute's quotes.
            let after = &rest[1..];
            let mut quote: Option<char> = None;
            let mut end = None;
            for (i, c) in after.char_indices() {
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == '"' || c == '\'' => quote = Some(c),
                    None if c == '>' => {
                        end = Some(i);
                        break;
                    }
                    None => {}
                }
            }
            let end = end.ok_or_else(|| XmlError("Unexpected end of start tag".into()))?;
            let mut inner = &after[..end];
            rest = &after[end + 1..];
            let self_closing = inner.ends_with('/');
            if self_closing {
                inner = &inner[..inner.len() - 1];
            }
            let name_end = inner.find(is_space).unwrap_or(inner.len());
            let name = &inner[..name_end];
            save_text(&mut stack, &mut text_data);
            let element = Element {
                name: name.to_string(),
                attributes: parse_attributes(&inner[name_end..], keep_attributes),
                children: Vec::new(),
            };
            if self_closing {
                stack.last_mut().expect("the document").children.push(Child::Element(element));
            } else {
                stack.push(element);
            }
        }
    }
    // Elements still open at the end are taken as they are.
    while stack.len() > 1 {
        let element = stack.pop().expect("an element");
        stack.last_mut().expect("the document").children.push(Child::Element(element));
    }
    Ok(Node::Object(compress(stack.pop().expect("the document").children)))
}
