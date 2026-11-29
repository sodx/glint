//! php-fpm started before `glint install` wrote its ini: php-fpm reads php.ini and conf.d only
//! when its master process starts, so web requests run without Glint while the CLI already has
//! it. Found from `ps` (each master names its config file) and the age of `99-glint.ini` next to
//! that config, with the exact command that restarts it (Valet, Herd, Homebrew, systemd).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A php-fpm master that started before Glint's ini for its PHP was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// "8.2", from the config path.
    pub version: String,
    /// The master's config file.
    pub conf: PathBuf,
    /// The command that restarts it.
    pub restart: String,
}

impl Stale {
    /// One sentence for a person or an agent.
    pub fn say(&self) -> String {
        format!("php-fpm for PHP {} started before Glint was set up, so web requests run without glint(); restart it: {}", self.version, self.restart)
    }
}

/// The ini `glint install` writes into each PHP's conf.d.
pub const INI: &str = "99-glint.ini";

/// Every stale php-fpm master on this machine (empty when there is none, or `ps` fails).
pub fn stale() -> Vec<Stale> {
    let Ok(out) = std::process::Command::new("ps").args(["-axo", "pid=,etime=,command="]).output() else { return Vec::new() };
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    stale_since(&String::from_utf8_lossy(&out.stdout), SystemTime::now(), crate::stale::setup_time(&home, "php"))
}

/// The stale masters of `ps` output. `setup_at`: when setup first covered PHP; without it, the
/// age of each master's `99-glint.ini` (setup run again rewrites it, so that can over-report).
pub fn stale_since(ps: &str, now: SystemTime, setup_at: Option<SystemTime>) -> Vec<Stale> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let ini_age = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let written = |p: &Path| if p.exists() { setup_at.or_else(|| ini_age(p)) } else { None };
    parse(ps, now, &written, &|p| p.exists(), &home)
}

/// `ps -axo etime=,command=` output to the stale masters. Pure, for tests: `mtime` and `exists`
/// stand in for the file system.
pub fn parse(ps: &str, now: SystemTime, mtime: &dyn Fn(&Path) -> Option<SystemTime>, exists: &dyn Fn(&Path) -> bool, home: &Path) -> Vec<Stale> {
    let mut found = Vec::new();
    for line in ps.lines() {
        let mut line = line.trim();
        // `pid=,etime=,command=` or `etime=,command=`.
        if let Some((first, rest)) = line.split_once(char::is_whitespace)
            && first.chars().all(|c| c.is_ascii_digit())
            && rest.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit())
            && !first.contains(':')
        {
            line = rest.trim_start();
        }
        let Some((etime, cmd)) = line.split_once(char::is_whitespace) else { continue };
        let Some(conf) = cmd.split_once("php-fpm: master process (").and_then(|(_, r)| r.strip_suffix(')')).map(PathBuf::from) else { continue };
        let Some(age) = elapsed(etime) else { continue };
        let Some(started) = now.checked_sub(age) else { continue };
        let Some(dir) = conf.parent() else { continue };
        let ini = dir.join("conf.d").join(INI);
        let Some(written) = mtime(&ini) else { continue };
        if written <= started {
            continue;
        }
        let version = version_of(&conf).unwrap_or_default();
        let restart = restart_for(&conf, &version, exists, home);
        let s = Stale { version, conf, restart };
        if !found.contains(&s) {
            found.push(s);
        }
    }
    found
}

/// `ps` etime: `mm:ss`, `hh:mm:ss` or `d-hh:mm:ss`.
pub(crate) fn elapsed(s: &str) -> Option<Duration> {
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let parts: Vec<u64> = rest.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let secs = match parts[..] {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some(Duration::from_secs(days * 86_400 + secs))
}

/// "8.2" from `/opt/homebrew/etc/php/8.2/php-fpm.conf` or `/etc/php/8.2/fpm/php-fpm.conf`.
fn version_of(conf: &Path) -> Option<String> {
    conf.components().filter_map(|c| c.as_os_str().to_str()).find(|c| {
        let mut it = c.split('.');
        matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty() && a.chars().all(|x| x.is_ascii_digit()) && b.chars().all(|x| x.is_ascii_digit()))
    }).map(str::to_owned)
}

fn restart_for(conf: &Path, version: &str, exists: &dyn Fn(&Path) -> bool, home: &Path) -> String {
    let c = conf.to_string_lossy();
    if c.contains("/Herd/") {
        return "herd restart".into();
    }
    if c.starts_with("/etc/php/") {
        return format!("sudo systemctl restart php{version}-fpm");
    }
    let valet = [home.join(".composer/vendor/bin/valet"), home.join(".config/composer/vendor/bin/valet"), PathBuf::from("/opt/homebrew/bin/valet"), PathBuf::from("/usr/local/bin/valet")];
    if valet.iter().any(|p| exists(p)) {
        return "valet restart".into();
    }
    let versioned = ["/opt/homebrew/Cellar", "/usr/local/Cellar"].iter().any(|d| exists(&Path::new(d).join(format!("php@{version}"))));
    if versioned { format!("brew services restart php@{version}") } else { "brew services restart php".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_master_older_than_the_ini_is_stale_with_its_restart_command() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100 * 86_400);
        let ini_at = now - Duration::from_secs(3600); // written an hour ago
        let ps = "87-02:03:04 php-fpm: master process (/opt/homebrew/etc/php/8.2/php-fpm.conf)\n\
                  10:00 php-fpm: master process (/opt/homebrew/etc/php/8.3/php-fpm.conf)\n\
                  5-00:00:00 php-fpm: pool www\n\
                  3-00:00:00 php-fpm: master process (/opt/homebrew/etc/php/8.0/php-fpm.conf)";
        let mtime = |p: &Path| (p.to_string_lossy().contains("/8.2/") || p.to_string_lossy().contains("/8.3/")).then_some(ini_at);
        let home = Path::new("/Users/me");
        let valet = |p: &Path| p == Path::new("/Users/me/.composer/vendor/bin/valet");
        let got = parse(ps, now, &mtime, &valet, home);
        assert_eq!(got.len(), 1, "8.3 started after the ini, 8.0 has no Glint ini: {got:?}");
        assert_eq!(got[0].version, "8.2");
        assert_eq!(got[0].restart, "valet restart");
        let brew = |p: &Path| p == Path::new("/opt/homebrew/Cellar/php@8.2");
        assert_eq!(parse(ps, now, &mtime, &brew, home)[0].restart, "brew services restart php@8.2");
        assert_eq!(parse(ps, now, &mtime, &|_| false, home)[0].restart, "brew services restart php");
        assert!(got[0].say().contains("restart it: valet restart"));
    }

    #[test]
    fn linux_and_herd_masters_name_their_own_restart() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10 * 86_400);
        let ps = "2-00:00:00 php-fpm: master process (/etc/php/8.1/fpm/php-fpm.conf)";
        let any = |_: &Path| Some(now - Duration::from_secs(60));
        let linux = parse(ps, now, &|p| p.ends_with("fpm/conf.d/99-glint.ini").then(|| any(p)).flatten(), &|_| false, Path::new("/home/me"));
        assert_eq!(linux[0].restart, "sudo systemctl restart php8.1-fpm");
        assert_eq!(elapsed("01:02"), Some(Duration::from_secs(62)));
        assert_eq!(elapsed("1-01:00:00"), Some(Duration::from_secs(90_000)));
        assert_eq!(elapsed("x"), None);
    }
}
