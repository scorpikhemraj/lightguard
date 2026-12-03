pub fn redact_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && is_path_start(&chars, i) {
            let start = i;
            let mut end = i;
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], '"' | '\'' | '<' | '>' | '|' | ')')
            {
                end += 1;
            }
            let path: String = chars[start..end].iter().collect();
            let base = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path);
            out.push_str(base);
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    if let Ok(user) = std::env::var("USER") {
        if user != "root" && user != "user" && user.len() > 2 {
            out = out.replace(&user, "user");
        }
    }
    out
}

fn is_path_start(chars: &[char], i: usize) -> bool {
    let prefixes = [
        "/home/", "/var/", "/opt/", "/usr/", "/srv/", "/mnt/", "/media/", "/root/", "/tmp/",
    ];
    prefixes.iter().any(|p| {
        let pchars: Vec<char> = p.chars().collect();
        chars.len() >= i + pchars.len() && chars[i..i + pchars.len()] == pchars[..]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_absolute_paths() {
        let input = "Killed /home/alice/secret/project.bin";
        let out = redact_text(input);
        assert!(out.contains("project.bin"));
        assert!(!out.contains("/home/alice"));
    }
}
