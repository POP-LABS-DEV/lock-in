use lockin_phone_ui::ScreenNode;

pub(crate) struct ParsedWindow {
    pub(crate) activity: String,
    pub(crate) nodes: Vec<ScreenNode>,
}

pub(crate) fn parse_window(xml: &str) -> Result<ParsedWindow, String> {
    let mut activity = String::new();
    let mut nodes = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if rest.starts_with('!') || rest.starts_with('?') || rest.starts_with('/') {
            continue;
        }
        let Some(end) = tag_end(rest) else {
            return Err("unclosed tag".to_owned());
        };
        let body = &rest[..end];
        rest = &rest[end + 1..];
        let name = body.split_whitespace().next().unwrap_or("");
        if name == "hierarchy" {
            activity = attr(body, "activity").unwrap_or_default();
        } else if name == "node" {
            let bounds = attr(body, "bounds").and_then(|value| parse_bounds(&value));
            let visible_to_user = match attr(body, "visible-to-user").as_deref() {
                Some("true") => true,
                Some("false") => false,
                _ => bounds.is_some_and(|(l, t, r, b)| r > l && b > t && r > 0 && b > 0),
            };
            let parent_index = attr(body, "parent-index").and_then(|v| v.parse::<usize>().ok());
            nodes.push(ScreenNode {
                text: attr(body, "text").unwrap_or_default(),
                content_desc: attr(body, "content-desc").unwrap_or_default(),
                view_id: attr(body, "resource-id").unwrap_or_default(),
                class_name: attr(body, "class").unwrap_or_default(),
                package_name: attr(body, "package").unwrap_or_default(),
                focused: attr(body, "focused").as_deref() == Some("true"),
                selected: attr(body, "selected").as_deref() == Some("true"),
                visible_to_user,
                bounds,
                parent_index,
                clickable: attr(body, "clickable").as_deref() == Some("true"),
                scrollable: attr(body, "scrollable").as_deref() == Some("true"),
            });
        }
    }
    if nodes.is_empty() {
        return Err("window dump has no nodes".to_owned());
    }
    Ok(ParsedWindow { activity, nodes })
}

fn parse_bounds(raw: &str) -> Option<(i32, i32, i32, i32)> {
    let trimmed = raw.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (first, second) = trimmed.split_once("][")?;
    let (left, top) = first.split_once(',')?;
    let (right, bottom) = second.split_once(',')?;
    Some((
        left.parse().ok()?,
        top.parse().ok()?,
        right.parse().ok()?,
        bottom.parse().ok()?,
    ))
}

fn tag_end(tag: &str) -> Option<usize> {
    let mut quoted = false;
    for (index, ch) in tag.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            '>' if !quoted => return Some(index),
            _ => {}
        }
    }
    None
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let value = tag[start..].split('"').next().unwrap_or("");
    Some(unescape(value))
}

fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
