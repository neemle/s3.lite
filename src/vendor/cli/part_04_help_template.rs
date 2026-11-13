//! Help rendering of the cli shim, faithful to urfave/cli v1 as used by github.com/minio/cli (help.go, flag.go):
//! the text/template subset the Silo help templates use ({{.Field}}, {{if .X}}, {{range .VisibleFlags}},
//! {{range .VisibleCommands}}, {{join .Names ", "}}, {{ "\t" }}), the per-flag `names\tusage (default: ...) [$ENV]`
//! line and the text/tabwriter column alignment (minwidth 1, padding 2, ' ').
use super::*;
use std::time::Duration;

/// goDuration formats a Duration like Go's `time.Duration.String()` ("0s", "5s", "1m0s", "1h30m0s", "1.5s").
pub(super) fn goDuration(d: Duration) -> String {
    let ns = d.as_nanos();
    if ns == 0 {
        return "0s".to_string();
    }
    if ns < 1_000_000_000 {
        let (v, unit) = if ns < 1_000 {
            (ns as f64, "ns")
        } else if ns < 1_000_000 {
            (ns as f64 / 1e3, "µs")
        } else {
            (ns as f64 / 1e6, "ms")
        };
        return format!("{}{}", trimFloat(v), unit);
    }
    let secs_total = ns / 1_000_000_000;
    let frac = ns % 1_000_000_000;
    let (h, m, s) = (secs_total / 3600, (secs_total / 60) % 60, secs_total % 60);
    let sec = if frac == 0 { format!("{}", s) } else { trimFloat(s as f64 + frac as f64 / 1e9) };
    let mut out = String::new();
    if h > 0 {
        out += &format!("{}h", h);
    }
    if h > 0 || m > 0 {
        out += &format!("{}m", m);
    }
    out + &sec + "s"
}

fn trimFloat(v: f64) -> String {
    let s = format!("{:.9}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// unquoteUsage extracts a `placeholder` in back quotes from the usage text (flag.go unquoteUsage).
fn unquoteUsage(usage: &str) -> (String, String) {
    if let Some(i) = usage.find('`') {
        if let Some(j) = usage[i + 1..].find('`') {
            let name = usage[i + 1..i + 1 + j].to_string();
            let u = format!("{}{}{}", &usage[..i], name, &usage[i + 2 + j..]);
            return (name, u);
        }
    }
    (String::new(), usage.to_string())
}

fn prefixedNames(fullName: &str, placeholder: &str) -> String {
    let parts: Vec<&str> = fullName.split(',').collect();
    let mut out = String::new();
    for (i, name) in parts.iter().enumerate() {
        let name = name.trim_matches(' ');
        out += if name.chars().count() == 1 { "-" } else { "--" };
        out += name;
        if !placeholder.is_empty() {
            out += " ";
            out += placeholder;
        }
        if i < parts.len() - 1 {
            out += ", ";
        }
    }
    out
}

/// stringifyFlag - `names [value]\tusage (default: x) [$ENV]` of one flag.
pub(super) fn stringifyFlag(f: &Flag) -> String {
    let (mut placeholder, usage) = unquoteUsage(f.Usage());
    let mut def = String::new();
    let mut needs = false;
    match f {
        Flag::String(x) | Flag::StringFlag(x) => {
            needs = true;
            if !x.Value.is_empty() {
                def = format!(" (default: {:?})", x.Value);
            }
        }
        Flag::Int(x) | Flag::IntFlag(x) => {
            needs = true;
            def = format!(" (default: {})", x.Value);
        }
        Flag::Duration(x) | Flag::DurationFlag(x) => {
            needs = true;
            def = format!(" (default: {})", goDuration(x.Value));
        }
        Flag::StringSlice(x) | Flag::StringSliceFlag(x) => {
            needs = true;
            let vals: Vec<String> = x.Value.iter().filter(|s| !s.is_empty()).map(|s| format!("{:?}", s)).collect();
            if !vals.is_empty() {
                def = format!(" (default: {})", vals.join(", "));
            }
        }
        Flag::Bool(_) | Flag::BoolFlag(_) => {}
    }
    if needs && placeholder.is_empty() {
        placeholder = "value".to_string();
    }
    let usageWithDefault = format!("{}{}", usage, def).trim().to_string();
    let env = f.EnvVar();
    let envText = if env.is_empty() { String::new() } else { format!(" [${}]", env.split(',').collect::<Vec<_>>().join(", $")) };
    format!("{}\t{}{}", prefixedNames(f.GetName(), &placeholder), usageWithDefault, envText)
}

/// Data of a help template execution (the fields the Silo templates reference).
pub(super) struct HelpData {
    pub fields: Vec<(&'static str, String)>,
    pub flags: Vec<String>,
    pub commands: Vec<(Vec<String>, String)>,
}

enum Node {
    Text(String),
    Field(String),
    Join(String, String),
    Literal(String),
    If(String, Vec<Node>),
    Range(String, Vec<Node>),
}

type Tokens = std::iter::Peekable<std::vec::IntoIter<(bool, String)>>;

fn parseNodes(tokens: &mut Tokens, inBlock: bool) -> Vec<Node> {
    let mut out = Vec::new();
    while let Some((isAction, text)) = tokens.next() {
        if !isAction {
            out.push(Node::Text(text));
            continue;
        }
        let t = text.trim();
        if t == "end" {
            if inBlock {
                return out;
            }
            continue;
        }
        if let Some(c) = t.strip_prefix("if ") {
            let body = parseNodes(tokens, true);
            out.push(Node::If(c.trim().trim_start_matches('.').to_string(), body));
        } else if let Some(c) = t.strip_prefix("range ") {
            let body = parseNodes(tokens, true);
            out.push(Node::Range(c.trim().trim_start_matches('.').to_string(), body));
        } else if let Some(rest) = t.strip_prefix("join ") {
            let (field, sep) = rest.split_once(' ').unwrap_or((rest, "\"\""));
            out.push(Node::Join(field.trim().trim_start_matches('.').to_string(), sep.trim().trim_matches('"').to_string()));
        } else if t.starts_with('"') {
            out.push(Node::Literal(t.trim_matches('"').replace("\\t", "\t").replace("\\n", "\n")));
        } else {
            out.push(Node::Field(t.trim_start_matches('.').to_string()));
        }
    }
    out
}

fn tokenize(tmpl: &str) -> Vec<(bool, String)> {
    let mut v = Vec::new();
    let mut rest = tmpl;
    while let Some(i) = rest.find("{{") {
        if i > 0 {
            v.push((false, rest[..i].to_string()));
        }
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) => {
                v.push((true, after[..j].to_string()));
                rest = &after[j + 2..];
            }
            None => {
                rest = "";
            }
        }
    }
    if !rest.is_empty() {
        v.push((false, rest.to_string()));
    }
    v
}

enum Dot<'a> {
    Root,
    Flag(&'a str),
    Command(&'a (Vec<String>, String)),
}

fn exec(nodes: &[Node], d: &HelpData, dot: &Dot, out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Literal(l) => out.push_str(l),
            Node::Field(f) => match dot {
                Dot::Flag(s) if f.is_empty() => out.push_str(s),
                Dot::Command(c) if f == "Usage" => out.push_str(&c.1),
                Dot::Root => {
                    if let Some((_, v)) = d.fields.iter().find(|(k, _)| k == f) {
                        out.push_str(v);
                    }
                }
                _ => {}
            },
            Node::Join(field, sep) => {
                if let Dot::Command(c) = dot {
                    if field == "Names" {
                        out.push_str(&c.0.join(sep));
                    }
                }
            }
            Node::If(cond, body) => {
                let truth = match cond.as_str() {
                    "VisibleFlags" => !d.flags.is_empty(),
                    "VisibleCommands" => !d.commands.is_empty(),
                    other => d.fields.iter().any(|(k, v)| *k == other && !v.is_empty()),
                };
                if truth {
                    exec(body, d, dot, out);
                }
            }
            Node::Range(coll, body) => match coll.as_str() {
                "VisibleFlags" => d.flags.iter().for_each(|f| exec(body, d, &Dot::Flag(f), out)),
                "VisibleCommands" => d.commands.iter().for_each(|c| exec(body, d, &Dot::Command(c), out)),
                _ => {}
            },
        }
    }
}

/// tabwrite - text/tabwriter.NewWriter(out, 1, 8, 2, ' ', 0): a run of consecutive lines that contain a tab forms a
/// column block; the cell before the first tab is padded to the widest cell of the block plus 2.
pub(super) fn tabwrite(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].contains('\t') {
            out.push_str(lines[i]);
            if i + 1 < lines.len() {
                out.push('\n');
            }
            i += 1;
            continue;
        }
        let mut j = i;
        while j < lines.len() && lines[j].contains('\t') {
            j += 1;
        }
        let width = lines[i..j].iter().map(|l| l.split('\t').next().unwrap_or("").chars().count()).max().unwrap_or(0) + 2;
        for l in &lines[i..j] {
            let (cell, rest) = l.split_once('\t').unwrap_or((l, ""));
            out.push_str(cell);
            out.push_str(&" ".repeat(width.saturating_sub(cell.chars().count()).max(1)));
            out.push_str(&rest.replace('\t', "  "));
            out.push('\n');
        }
        i = j;
    }
    out
}

/// renderHelp executes a help template and aligns its tab separated columns.
pub(super) fn renderHelp(tmpl: &str, data: &HelpData) -> String {
    let mut toks = tokenize(tmpl).into_iter().peekable();
    let nodes = parseNodes(&mut toks, false);
    let mut out = String::new();
    exec(&nodes, data, &Dot::Root, &mut out);
    tabwrite(&out)
}
