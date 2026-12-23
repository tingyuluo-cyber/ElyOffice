//! Fill the date fields of a new daily note while keeping the template's layout.

use jiff::civil::Date;

pub(super) fn fill_date(template: &str, date: &str) -> String {
    let mut note = String::with_capacity(template.len());
    let template = if let Some(without_bom) = template.strip_prefix('\u{feff}') {
        note.push('\u{feff}');
        without_bom
    } else {
        template
    };
    let mut lines = template.lines();
    let front_end = lines
        .next()
        .filter(|line| line.trim_end() == "---")
        .and_then(|_| {
            lines
                .position(|line| matches!(line.trim_end(), "---" | "..."))
                .map(|index| index + 1)
        });
    let mut root_indent = None;
    let mut at_start = true;
    let mut lines = template.split_inclusive('\n').enumerate();
    while let Some((index, line)) = lines.next() {
        let changed = if front_end.is_some_and(|end| index > 0 && index < end) {
            let key = line.trim_start_matches([' ', '\t']);
            let indent = line.len() - key.len();
            if !is_content(key) || *root_indent.get_or_insert(indent) != indent {
                None
            } else {
                let continued = || {
                    lines
                        .clone()
                        .take_while(|(index, _)| Some(*index) != front_end)
                        .map(|(_, line)| line)
                        .find(|line| is_content(line))
                        .is_some_and(|line| {
                            let rest = line.trim_start_matches([' ', '\t']);
                            line.len() - rest.len() > indent || rest.starts_with("- ")
                        })
                };
                date_field(line, key, date, continued)
            }
        } else if front_end.is_none_or(|end| index > end) && at_start && !line.trim().is_empty() {
            at_start = false;
            heading_date(line, date)
        } else {
            None
        };
        note.push_str(&changed.as_deref().unwrap_or(line).replace("{{date}}", date));
    }
    note
}

fn is_content(line: &str) -> bool {
    let line = line.trim_start();
    !line.is_empty() && !line.starts_with('#')
}

fn date_field(
    line: &str,
    key: &str,
    date: &str,
    continued: impl FnOnce() -> bool,
) -> Option<String> {
    let rest = ["date", "'date'", "\"date\""]
        .into_iter()
        .find_map(|name| {
            key.strip_prefix(name)?
                .trim_start_matches([' ', '\t'])
                .strip_prefix(':')
        })?;
    let (value, ending) = rest.split_at(rest.trim_end_matches(['\r', '\n']).len());
    if !value.is_empty() && !value.starts_with([' ', '\t']) {
        return None;
    }
    let prefix = &line[..line.len() - rest.len()];
    let value_start = value.trim_start_matches([' ', '\t']);
    let spacing = &value[..value.len() - value_start.len()];
    let date_template = value_start.starts_with("{{date}}") || value_start.starts_with("{{date:");
    if value_start.starts_with(['|', '>', '[', '{', '&', '*', '!']) && !date_template || continued()
    {
        return None;
    }
    let (quote, suffix) = match value_start.as_bytes().first() {
        Some(b'\'' | b'"') => {
            let quote = value_start.as_bytes()[0];
            let end = closing_quote(value_start, quote)?;
            let suffix = &value_start[end..];
            if !suffix.trim_start().is_empty() && !suffix.trim_start().starts_with('#') {
                return None;
            }
            (&value_start[..1], suffix)
        }
        _ => {
            let comment = value_start.match_indices('#').find_map(|(index, _)| {
                (index == 0 || value_start[..index].ends_with([' ', '\t'])).then_some(index)
            });
            let content = &value_start[..comment.unwrap_or(value_start.len())];
            (
                "",
                &value_start[content.trim_end_matches([' ', '\t']).len()..],
            )
        }
    };
    let spacing = if spacing.is_empty() { " " } else { spacing };
    let after = if suffix.starts_with('#') { " " } else { "" };
    Some(format!(
        "{prefix}{spacing}{quote}{date}{quote}{after}{suffix}{ending}"
    ))
}

fn closing_quote(value: &str, quote: u8) -> Option<usize> {
    let mut bytes = value.bytes().enumerate().skip(1).peekable();
    while let Some((index, byte)) = bytes.next() {
        if quote == b'"' && byte == b'\\' {
            bytes.next();
        } else if byte == quote
            && (quote != b'\'' || bytes.next_if(|&(_, next)| next == quote).is_none())
        {
            return Some(index + 1);
        }
    }
    None
}

fn heading_date(line: &str, date: &str) -> Option<String> {
    let title = line.strip_prefix("# ")?;
    let rest = title.trim_start_matches([' ', '\t', '\'', '"']);
    let (old, after) = rest.split_at_checked(10)?;
    old.parse::<Date>().ok()?;
    if !after.is_empty() && !after.starts_with([' ', '\t', '\r', '\n', '\'', '"']) {
        return None;
    }
    let prefix = &line[..line.len() - rest.len()];
    Some(format!("{prefix}{date}{after}"))
}
