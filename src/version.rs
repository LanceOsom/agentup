//! Version strings as printed by the supported tools.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub nums: Vec<u64>,
    pub pre: Option<String>,
}

impl Version {
    /// First `N.N[.N...][-suffix]` token in `text`, with an optional leading `v`.
    pub fn find(text: &str) -> Option<Version> {
        text.split(|c: char| c.is_whitespace() || "(),|".contains(c))
            .find_map(Version::parse)
    }

    pub fn parse(token: &str) -> Option<Version> {
        let token = token.strip_prefix('v').unwrap_or(token);
        let token = token.split('+').next()?;
        let (core, pre) = match token.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (token, None),
        };
        let nums = core
            .split('.')
            .map(|n| n.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
        (nums.len() >= 2).then_some(Version { nums, pre })
    }

    pub fn is_stable(&self) -> bool {
        self.pre.is_none()
    }

    /// True when `self` is older than `other` by release numbers.
    pub fn older_than(&self, other: &Version) -> bool {
        let len = self.nums.len().max(other.nums.len());
        let pad = |v: &Version| {
            let mut n = v.nums.clone();
            n.resize(len, 0);
            n
        };
        let (a, b) = (pad(self), pad(other));
        a < b || (a == b && !self.is_stable() && other.is_stable())
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let core: Vec<String> = self.nums.iter().map(u64::to_string).collect();
        f.write_str(&core.join("."))?;
        match &self.pre {
            Some(p) => write!(f, "-{p}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_output_shapes() {
        for (text, want) in [
            ("2.1.358 (Claude Code)", "2.1.358"),
            ("codex-cli 0.180.0-alpha.5.1", "0.180.0-alpha.5.1"),
            ("opencode v2.6.7", "2.6.7"),
            ("1.6.4", "1.6.4"),
        ] {
            assert_eq!(Version::find(text).unwrap().to_string(), want);
        }
        assert_eq!(Version::find("no version here 7"), None);
    }

    #[test]
    fn ordering() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.9.0").older_than(&v("1.10.0")));
        assert!(v("2.0.0-rc.1").older_than(&v("2.0.0")));
        assert!(!v("2.0").older_than(&v("2.0.0")));
    }
}
