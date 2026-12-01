use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::process::Command;

use ra_ap_rustc_lexer::{FrontmatterAllowed, TokenKind, tokenize};

const BASELINE_FILE: &str = "comment-baseline.json";
const EXCLUDED_PREFIXES: [&str; 1] = ["vendor/"];
const UPDATE_VAR: &str = "COMMENT_RATCHET_UPDATE";
const REPORT_VAR: &str = "COMMENT_RATCHET_REPORT";

#[derive(Debug, PartialEq)]
struct Comment {
    line: usize,
    text: String,
}

#[test]
fn comments_never_increase_beyond_baseline() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let baseline_path = root.join(BASELINE_FILE);
    let baseline: BTreeMap<String, usize> = std::fs::read_to_string(&baseline_path)
        .map(|text| serde_json::from_str(&text).expect("comment-baseline.json must map paths to counts"))
        .unwrap_or_default();
    let found = scan_repository(root);

    if std::env::var_os(REPORT_VAR).is_some() {
        for (path, comments) in &found {
            for comment in comments {
                println!("{path}:{}: {}", comment.line, comment.text);
            }
        }
    }

    let mut errors = Vec::new();
    for (path, comments) in &found {
        let allowed = baseline.get(path).copied().unwrap_or(0);
        if comments.len() > allowed {
            errors.push(format!("{path} has {} comments but the baseline allows {allowed}:", comments.len()));
            errors.extend(comments.iter().map(|comment| format!("  {path}:{}: {}", comment.line, comment.text)));
        }
    }

    let tightened: BTreeMap<String, usize> = baseline
        .iter()
        .filter_map(|(path, &allowed)| {
            let current = found.get(path).map_or(0, Vec::len);
            (current > 0).then(|| (path.clone(), allowed.min(current)))
        })
        .collect();
    if tightened != baseline {
        if std::env::var_os(UPDATE_VAR).is_some() {
            let json = serde_json::to_string_pretty(&tightened).unwrap();
            std::fs::write(&baseline_path, json + "\n").expect("cannot write comment-baseline.json");
        } else {
            errors.push(format!(
                "{BASELINE_FILE} is stale because comments were removed; rerun with {UPDATE_VAR}=1 to tighten it"
            ));
        }
    }

    assert!(errors.is_empty(), "Comments are banned (run /delete-comment):\n{}", errors.join("\n"));
}

fn scan_repository(root: &Path) -> BTreeMap<String, Vec<Comment>> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .expect("git is required to list repository files");
    assert!(output.status.success(), "git ls-files failed");

    String::from_utf8(output.stdout)
        .expect("git paths must be UTF-8")
        .split('\0')
        .filter(|path| !path.is_empty() && !EXCLUDED_PREFIXES.iter().any(|prefix| path.starts_with(prefix)))
        .filter_map(|path| {
            let source = std::fs::read_to_string(root.join(path)).ok()?;
            let comments = find_comments(path, &source)?;
            (!comments.is_empty()).then(|| (path.to_owned(), comments))
        })
        .collect()
}

fn find_comments(path: &str, source: &str) -> Option<Vec<Comment>> {
    let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    let spans = match extension.as_str() {
        "rs" => rust_comments(source),
        "ps1" | "psm1" | "psd1" => powershell_comments(source),
        "toml" => toml_comments(source),
        "css" => c_like_comments(source, false, b"\"'"),
        "json" => c_like_comments(source, true, b"\""),
        _ => return None,
    };
    Some(
        spans
            .into_iter()
            .map(|span| Comment {
                line: source[..span.start].matches('\n').count() + 1,
                text: source[span].lines().next().unwrap_or_default().trim().to_owned(),
            })
            .collect(),
    )
}

fn rust_comments(source: &str) -> Vec<Range<usize>> {
    let mut offset = 0;
    tokenize(source, FrontmatterAllowed::No)
        .filter_map(|token| {
            let span = offset..offset + token.len as usize;
            offset = span.end;
            matches!(token.kind, TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }).then_some(span)
        })
        .collect()
}

fn powershell_comments(source: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    powershell_code(source.as_bytes(), 0, false, &mut spans);
    spans
}

fn powershell_code(bytes: &[u8], mut index: usize, nested: bool, spans: &mut Vec<Range<usize>>) -> usize {
    let mut depth = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'<' if bytes.get(index + 1) == Some(&b'#') => {
                let end = find(bytes, index + 2, b"#>").map_or(bytes.len(), |end| end + 2);
                spans.push(index..end);
                index = end;
            }
            b'#' if index == 0 || b" \t\r\n;(){}|&,=".contains(&bytes[index - 1]) => {
                let end = line_end(bytes, index);
                spans.push(index..end);
                index = end;
            }
            b'@' if matches!(bytes.get(index + 1), Some(b'\'' | b'"')) => {
                let terminator: &[u8] = if bytes[index + 1] == b'"' { b"\n\"@" } else { b"\n'@" };
                index = find(bytes, index + 2, terminator).map_or(bytes.len(), |end| end + terminator.len());
            }
            b'\'' => index = quoted(bytes, index + 1, b'\'', None),
            b'"' => index = powershell_double_quoted(bytes, index + 1, spans),
            b'`' => index += 2,
            b'(' => {
                depth += 1;
                index += 1;
            }
            b')' if nested && depth == 0 => return index + 1,
            b')' => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            _ => index += 1,
        }
    }
    bytes.len()
}

fn powershell_double_quoted(bytes: &[u8], mut index: usize, spans: &mut Vec<Range<usize>>) -> usize {
    while index < bytes.len() {
        match bytes[index] {
            b'`' => index += 2,
            b'"' if bytes.get(index + 1) == Some(&b'"') => index += 2,
            b'"' => return index + 1,
            b'$' if bytes.get(index + 1) == Some(&b'(') => index = powershell_code(bytes, index + 2, true, spans),
            _ => index += 1,
        }
    }
    bytes.len()
}

fn toml_comments(source: &str) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        index = match bytes[index] {
            b'#' => {
                let end = line_end(bytes, index);
                spans.push(index..end);
                end
            }
            b'"' if bytes[index..].starts_with(b"\"\"\"") => skip_multiline(bytes, index + 3, b"\"\"\"", true),
            b'\'' if bytes[index..].starts_with(b"'''") => skip_multiline(bytes, index + 3, b"'''", false),
            b'"' => quoted(bytes, index + 1, b'"', Some(b'\\')),
            b'\'' => quoted(bytes, index + 1, b'\'', None),
            _ => index + 1,
        };
    }
    spans
}

fn c_like_comments(source: &str, line_comments: bool, quotes: &[u8]) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        index = if bytes[index..].starts_with(b"/*") {
            let end = find(bytes, index + 2, b"*/").map_or(bytes.len(), |end| end + 2);
            spans.push(index..end);
            end
        } else if line_comments && bytes[index..].starts_with(b"//") {
            let end = line_end(bytes, index);
            spans.push(index..end);
            end
        } else if quotes.contains(&bytes[index]) {
            quoted(bytes, index + 1, bytes[index], Some(b'\\'))
        } else {
            index + 1
        };
    }
    spans
}

fn quoted(bytes: &[u8], mut index: usize, quote: u8, escape: Option<u8>) -> usize {
    while index < bytes.len() {
        if Some(bytes[index]) == escape {
            index += 2;
        } else if bytes[index] == quote {
            if escape.is_none() && bytes.get(index + 1) == Some(&quote) {
                index += 2;
            } else {
                return index + 1;
            }
        } else {
            index += 1;
        }
    }
    bytes.len()
}

fn skip_multiline(bytes: &[u8], mut index: usize, terminator: &[u8], escapes: bool) -> usize {
    while index < bytes.len() {
        if escapes && bytes[index] == b'\\' {
            index += 2;
        } else if bytes[index..].starts_with(terminator) {
            return index + terminator.len();
        } else {
            index += 1;
        }
    }
    bytes.len()
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|position| position + from)
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    find(bytes, from, b"\n").map_or(bytes.len(), |end| if bytes[end - 1] == b'\r' { end - 1 } else { end })
}

fn lines(path: &str, source: &str) -> Vec<usize> {
    find_comments(path, source).unwrap().into_iter().map(|comment| comment.line).collect()
}

#[test]
fn rust_comments_ignore_attributes_strings_and_lifetimes() {
    let source = "#![allow(dead_code)]\nfn f<'a>(s: &'a str) -> &'a str { \"// no\"; r#\"/* no */\"#; s }\n/// doc\n/* outer /* nested */ */\nlet c = '/'; // tail\n";
    assert_eq!(lines("x.rs", source), vec![3, 4, 5]);
}

#[test]
fn powershell_comments_ignore_strings_and_inline_hashes() {
    let source = "$a = 'it''s # no'\n$b = \"x `\" # no $(\"# no\" + 1) y\"\nWrite-Host a#b\n# yes\n<# block\n#> $c = 1 # tail\n@'\n# no\n'@\n";
    assert_eq!(lines("x.ps1", source), vec![4, 5, 6]);
}

#[test]
fn toml_css_and_json_comments_ignore_strings() {
    assert_eq!(lines("x.toml", "a = \"# no\"\nb = '''\n# no\n''' # yes\n# yes\n"), vec![4, 5]);
    assert_eq!(lines("x.css", "#id { content: \"/* no */\"; }\n/* yes */\n"), vec![2]);
    assert_eq!(lines("x.json", "{ \"url\": \"https://x\" // yes\n}\n"), vec![1]);
}

#[test]
fn eslint_owned_and_unknown_files_are_skipped() {
    assert_eq!(find_comments("x.ts", "// owned by eslint"), None);
    assert_eq!(find_comments("README.md", "<!-- prose -->"), None);
}
