use anyhow::Context;

pub const TENANT_ROOT: &str = "/tmp/tenants";

pub fn tenant_sandbox_dir(tenant_id: &str) -> String {
    format!("{TENANT_ROOT}/{tenant_id}")
}

/// String-only path validation (no filesystem access).
/// Callers must canonicalize paths before calling this if real FS resolution is needed.
/// Uses Path::components() to detect ParentDir (..) components correctly — avoids
/// false positives on valid filenames like "file..log" and false negatives from
/// substring matching.
pub fn validate_tenant_path(tenant_id: &str, path: &str) -> bool {
    use std::path::{Component, Path};
    // Reject any path containing ".." components (path traversal prevention)
    if Path::new(path).components().any(|c| c == Component::ParentDir) {
        return false;
    }
    let allowed_prefix = format!("{TENANT_ROOT}/{tenant_id}/");
    path.starts_with(&allowed_prefix)
}

/// Try to add a path rule; skip silently if the path doesn't exist.
fn try_add_path_rule(
    ruleset: landlock::RulesetCreated,
    path: &str,
    access: landlock::BitFlags<landlock::AccessFs>,
) -> anyhow::Result<landlock::RulesetCreated> {
    use landlock::{PathBeneath, PathFd, PathFdError, RulesetCreatedAttr};
    match PathFd::new(path) {
        Ok(fd) => {
            ruleset.add_rule(PathBeneath::new(fd, access))
                .with_context(|| format!("add landlock rule for {path}"))
        }
        Err(PathFdError::OpenCall { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            tracing::debug!("Landlock: skipping {path} (not found on this system)");
            Ok(ruleset)
        }
        Err(e) => Err(anyhow::anyhow!(e)).with_context(|| format!("open {path} for landlock rule")),
    }
}

/// IMPORTANT: Do NOT call this in tests — it is irreversible for the current process.
/// Call once at Worker process startup.
pub fn apply_process_landlock() -> anyhow::Result<()> {
    use landlock::{Access, AccessFs, ABI, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr};

    std::fs::create_dir_all(TENANT_ROOT)
        .context("cannot create /tmp/tenants")?;

    let abi = ABI::V3;
    let read_only = AccessFs::ReadFile | AccessFs::ReadDir;

    let ruleset = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .context("landlock handle_access failed")?
        .create()
        .context("landlock create ruleset failed")?;

    // Required paths (must exist)
    let ruleset = ruleset
        .add_rule(PathBeneath::new(
            PathFd::new("/usr/lib").context("open /usr/lib")?,
            read_only,
        ))
        .context("add rule /usr/lib")?
        .add_rule(PathBeneath::new(
            PathFd::new(TENANT_ROOT).context("open /tmp/tenants")?,
            AccessFs::from_all(abi),
        ))
        .context("add rule /tmp/tenants")?;

    // Optional paths (may not exist on all distributions)
    let ruleset = try_add_path_rule(ruleset, "/lib", read_only)?;
    let ruleset = try_add_path_rule(ruleset, "/etc/ssl", read_only)?;

    let status = ruleset
        .restrict_self()
        .context("landlock restrict_self failed")?;

    tracing::info!("Landlock applied: ruleset status = {:?}", status.ruleset);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tenant_sandbox_dir_format() {
        let dir = tenant_sandbox_dir("550e8400-e29b-41d4-a716-446655440000");
        assert_eq!(dir, "/tmp/tenants/550e8400-e29b-41d4-a716-446655440000");
    }

    #[test]
    fn test_validate_tenant_path_allows_own_dir() {
        let tid = "aaa-bbb-ccc";
        let path = "/tmp/tenants/aaa-bbb-ccc/output.txt";
        assert!(validate_tenant_path(tid, path));
    }

    #[test]
    fn test_validate_tenant_path_blocks_other_tenant() {
        let tid = "tenant-a";
        let path = "/tmp/tenants/tenant-b/secret.txt";
        assert!(!validate_tenant_path(tid, path));
    }

    #[test]
    fn test_validate_tenant_path_blocks_escape() {
        let tid = "tenant-x";
        let path = "/tmp/tenants/tenant-x/../tenant-y/file";
        assert!(!validate_tenant_path(tid, path));
    }

    #[test]
    fn test_validate_tenant_path_blocks_root() {
        let tid = "tenant-x";
        assert!(!validate_tenant_path(tid, "/etc/passwd"));
        assert!(!validate_tenant_path(tid, "/root/.ssh/id_rsa"));
    }

    #[test]
    fn test_validate_tenant_path_blocks_prefix_collision() {
        let tid = "abc";
        let path = "/tmp/tenants/abcevil/file";
        assert!(!validate_tenant_path(tid, path));
    }

    #[test]
    fn test_validate_tenant_path_requires_trailing_slash() {
        let tid = "abc";
        let path = "/tmp/tenants/abc";
        assert!(!validate_tenant_path(tid, path));
    }
}
