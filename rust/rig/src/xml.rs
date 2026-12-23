//! Lecture du flux XML d'INDI au fil de l'eau : une suite d'éléments sans racine, qui arrivent
//! découpés n'importe où.

/// Un élément et ses enfants directs. Les textes restent en octets : une image peut y peser 100 Mo.
#[derive(Debug, Default)]
pub struct Element {
    pub tag: String,
    pub attributes: Vec<(String, Vec<u8>)>,
    pub content: Vec<u8>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn get(&self, key: &str) -> Option<String> {
        self.attributes.iter().find(|(k, _)| k == key).map(|(_, v)| text(v))
    }

    pub fn text(&self) -> String {
        text(&self.content)
    }
}

/// Texte lisible, sans espaces autour. Certains pilotes n'écrivent pas en UTF-8 : Latin-1 alors.
fn text(raw: &[u8]) -> String {
    let raw = decode(raw);
    let text = String::from_utf8(raw).unwrap_or_else(|e| e.into_bytes().iter().map(|b| *b as char).collect());
    text.trim().to_string()
}

/// Remplace `&amp;`, `&#233;` et les autres.
fn decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let end = if raw[at] == b'&' { raw[at..].iter().take(12).position(|c| *c == b';') } else { None };
        if let Some(end) = end {
            let name = std::str::from_utf8(&raw[at + 1..at + end]).unwrap_or("");
            let number = name.strip_prefix('#').and_then(|n| match n.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            });
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => number.and_then(char::from_u32),
            };
            if let Some(c) = c {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                at += end + 1;
                continue;
            }
        }
        // Certains pilotes laissent passer des caractères interdits en XML
        if raw[at] >= 32 || matches!(raw[at], b'\t' | b'\n' | b'\r') {
            out.push(raw[at]);
        }
        at += 1;
    }
    out
}

#[derive(Default)]
pub struct Reader {
    buffer: Vec<u8>,
    open: Vec<Element>,
}

impl Reader {
    /// Ajoute des octets ; rend les éléments complets. `Err` : ce n'est pas du XML.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Element>, ()> {
        self.buffer.extend_from_slice(bytes);
        let mut done = Vec::new();
        let mut at = 0;
        loop {
            let rest = &self.buffer[at..];
            if rest.first() != Some(&b'<') {
                // Texte : tout ce qui précède la prochaine balise
                let end = rest.iter().position(|c| *c == b'<').map_or(self.buffer.len(), |n| at + n);
                if let Some(element) = self.open.last_mut() {
                    if element.children.is_empty() {
                        element.content.extend_from_slice(&self.buffer[at..end]);
                    }
                }
                at = end;
                if at == self.buffer.len() {
                    break;
                }
                continue;
            }
            let special = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")];
            if let Some((start, stop)) = special.iter().find(|(s, _)| rest.starts_with(s.as_bytes())) {
                let Some(n) = find(&rest[start.len()..], stop.as_bytes()) else { break };
                let inside = at + start.len()..at + start.len() + n;
                if *start == "<![CDATA[" {
                    if let Some(element) = self.open.last_mut() {
                        element.content.extend_from_slice(&self.buffer[inside.clone()]);
                    }
                }
                at = inside.end + stop.len();
                continue;
            }
            if special.iter().any(|(s, _)| s.as_bytes().starts_with(rest)) {
                break; // début de balise coupé
            }
            let Some(end) = tag_end(rest) else {
                if rest.len() > 1_000_000 {
                    return Err(()); // aucune balise n'est si longue
                }
                break;
            };
            let tag = &rest[1..end];
            let next = at + end + 1;
            if let Some(name) = tag.strip_prefix(b"/") {
                let element = self.open.pop().ok_or(())?;
                if name.trim_ascii() != element.tag.as_bytes() {
                    return Err(());
                }
                self.close(element, &mut done);
            } else if !tag.starts_with(b"!") {
                let (tag, alone) = match tag.strip_suffix(b"/") {
                    Some(tag) => (tag, true),
                    None => (tag, false),
                };
                let element = opening(tag)?;
                if alone {
                    self.close(element, &mut done);
                } else {
                    self.open.push(element);
                }
            }
            at = next;
        }
        self.buffer.drain(..at);
        Ok(done)
    }

    fn close(&mut self, element: Element, done: &mut Vec<Element>) {
        match self.open.last_mut() {
            Some(parent) => parent.children.push(element),
            None => done.push(element),
        }
    }
}

fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|w| w == what)
}

/// Place du « > » qui ferme une balise ; il peut aussi y en avoir entre guillemets.
fn tag_end(tag: &[u8]) -> Option<usize> {
    let mut quote = None;
    tag.iter().position(|&c| {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None => return c == b'>',
        }
        false
    })
}

fn opening(tag: &[u8]) -> Result<Element, ()> {
    let end = tag.iter().position(u8::is_ascii_whitespace).unwrap_or(tag.len());
    let name = |raw: &[u8]| std::str::from_utf8(raw).map(str::to_string).map_err(|_| ());
    let mut element = Element { tag: name(&tag[..end])?, ..Element::default() };
    if element.tag.is_empty() {
        return Err(());
    }
    let mut rest = tag[end..].trim_ascii();
    while !rest.is_empty() {
        let equal = rest.iter().position(|c| *c == b'=').ok_or(())?;
        let key = name(rest[..equal].trim_ascii())?;
        let value = rest[equal + 1..].trim_ascii_start();
        let quote = *value.first().filter(|c| **c == b'"' || **c == b'\'').ok_or(())?;
        let end = value[1..].iter().position(|c| *c == quote).ok_or(())? + 1;
        element.attributes.push((key, value[1..end].to_vec()));
        rest = value[end + 1..].trim_ascii_start();
    }
    Ok(element)
}
