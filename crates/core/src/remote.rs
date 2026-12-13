//! Normalisation of Git remote URLs.
//!
//! A code repository is linked to a board through its remote. SSH and HTTPS
//! remotes of the same repository must match, so user names, ports, schemes
//! and the `.git` suffix are ignored: `git@host:group/repo.git`,
//! `ssh://git@host:2222/group/repo` and `https://host/group/repo.git` all
//! become `host/group/repo`.

/// Returns the normalised form `host/path` or `None` if the remote cannot be
/// understood.
pub fn normalize_remote(remote: &str) -> Option<String> {
    let remote = remote.trim();
    if remote.is_empty() {
        return None;
    }
    let (host, path) = if let Some((scheme, rest)) = remote.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "ssh" | "git" | "http" | "https" | "git+ssh" | "ssh+git") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = strip_port(host);
        (host.to_string(), path.to_string())
    } else {
        // scp-like syntax: [user@]host:path
        let (authority, path) = remote.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        (host.to_string(), path.to_string())
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let mut path = path.trim_matches('/').to_string();
    if let Some(stripped) = path.strip_suffix(".git") {
        path = stripped.to_string();
    }
    let path = path.trim_matches('/');
    if path.is_empty() || path.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return None;
    }
    Some(format!("{host}/{path}"))
}

fn strip_port(host: &str) -> &str {
    if host.starts_with('[') {
        // IPv6 literal: keep as is apart from a trailing port.
        return host.rsplit_once("]:").map_or(host, |(h, _)| h).trim_start_matches('[').trim_end_matches(']');
    }
    host.split_once(':').map_or(host, |(h, _)| h)
}

/// Whether two remotes point to the same repository.
pub fn same_repository(a: &str, b: &str) -> bool {
    match (normalize_remote(a), normalize_remote(b)) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_match() {
        let expected = Some("vt-git-01.example.de/applications/scope".to_string());
        assert_eq!(normalize_remote("git@vt-git-01.example.de:applications/scope.git"), expected);
        assert_eq!(normalize_remote("ssh://git@vt-git-01.example.de:11009/applications/scope.git"), expected);
        assert_eq!(normalize_remote("https://vt-git-01.example.de/applications/scope"), expected);
        assert_eq!(normalize_remote("https://user:token@VT-GIT-01.example.de/applications/scope.git/"), expected);
        assert!(same_repository(
            "git@vt-git-01.example.de:applications/scope.git",
            "https://vt-git-01.example.de/Applications/Scope"
        ));
    }

    #[test]
    fn rejects_nonsense() {
        assert_eq!(normalize_remote(""), None);
        assert_eq!(normalize_remote("/local/path/repo"), None);
        assert_eq!(normalize_remote("file:///tmp/repo"), None);
        assert_eq!(normalize_remote("https://host/"), None);
        assert_eq!(normalize_remote("https://host/a/../b"), None);
    }
}
