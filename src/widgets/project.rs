//! `project` widget: the working directory's name and its git branch.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use super::{Ctx, Spec};
use crate::style;

pub const SPEC: Spec = Spec {
    id: "project",
    label: "Project",
    description: "Folder name and git branch, with * when tracked files differ from the last commit. Outside a git repository only the folder is shown.",
    sample: "📁 statusrail (main*)",
    options: &[],
    render: |ctx| Some(render(ctx)),
};

#[derive(Debug, PartialEq, Eq)]
struct GitState {
    branch: String,
    dirty: bool,
}

fn non_empty(dir: Option<&str>) -> Option<&str> {
    dir.filter(|dir| !dir.is_empty())
}

fn render(ctx: &Ctx<'_>) -> String {
    let workspace = &ctx.input.workspace;
    let Some(dir) =
        non_empty(workspace.current_dir.as_deref()).or_else(|| non_empty(ctx.input.cwd.as_deref()))
    else {
        return text(None, None);
    };
    // The session may have moved out of the repository it was started in; the project's branch still applies.
    let git =
        git_state(dir).or_else(|| non_empty(workspace.project_dir.as_deref()).and_then(git_state));
    text(Some(dir), git.as_ref())
}

fn text(dir: Option<&str>, git: Option<&GitState>) -> String {
    let Some(dir) = dir else {
        return style::paint(style::FOLDER, "📁 -");
    };
    let folder = Path::new(dir)
        .file_name()
        .map_or_else(|| dir.into(), |name| name.to_string_lossy());
    let folder = style::paint(style::FOLDER, &format!("📁 {folder}"));
    match git {
        Some(git) => {
            let mark = if git.dirty { "*" } else { "" };
            let branch = style::paint(style::BRANCH, &format!("({}{mark})", git.branch));
            format!("{folder} {branch}")
        }
        None => folder,
    }
}

fn spawn_git(dir: &str, args: &[&str], stdout: Stdio) -> Option<Child> {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // A status line runs next to the user's own git commands and must never hold the index lock.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// `None` when `dir` is not inside a git work tree or git is not installed.
fn git_state(dir: &str) -> Option<GitState> {
    // Both processes are started before either is waited on, so they run at the same time.
    let branch = spawn_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"], Stdio::piped());
    let diff = spawn_git(dir, &["diff", "--quiet", "HEAD"], Stdio::null());
    let branch = branch.and_then(|child| child.wait_with_output().ok());
    let clean = diff
        .and_then(|mut child| child.wait().ok())
        .is_some_and(|status| status.success());
    let branch = String::from_utf8_lossy(&branch?.stdout).trim().to_owned();
    (!branch.is_empty()).then_some(GitState {
        branch,
        dirty: !clean,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::Config;
    use crate::testing::{Sandbox, input};

    /// Runs git with a fixed identity and no hooks or signing, so the test does not depend on global config.
    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=statusrail test",
                "-c",
                "user.email=test@statusrail.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn repo_with_one_commit(sandbox: &Sandbox) -> std::path::PathBuf {
        let repo = sandbox.dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet", "--initial-branch", "trunk"]);
        std::fs::write(repo.join("tracked.txt"), "one\n").unwrap();
        git(&repo, &["add", "tracked.txt"]);
        git(&repo, &["commit", "--quiet", "--message", "first"]);
        repo
    }

    fn rendered(sandbox: &Sandbox, json: &str) -> String {
        let input = input(json);
        let config = Config::default();
        style::strip(&render(&Ctx::new(&input, &config, &sandbox.env)))
    }

    fn workspace_json(current_dir: &Path, project_dir: Option<&Path>) -> String {
        serde_json::json!({"workspace": {"current_dir": current_dir, "project_dir": project_dir}})
            .to_string()
    }

    #[test]
    fn folder_branch_and_dirty_mark_have_their_own_colors() {
        let git = GitState {
            branch: "main".to_owned(),
            dirty: true,
        };
        assert_eq!(
            text(Some("/work/statusrail"), Some(&git)),
            format!(
                "{} {}",
                style::paint(style::FOLDER, "📁 statusrail"),
                style::paint(style::BRANCH, "(main*)")
            )
        );
    }

    #[test]
    fn text_without_git_or_directory() {
        assert_eq!(style::strip(&text(Some("/tmp/notes/"), None)), "📁 notes");
        assert_eq!(style::strip(&text(Some("/"), None)), "📁 /");
        assert_eq!(style::strip(&text(None, None)), "📁 -");
    }

    #[test]
    fn clean_repo_shows_the_branch_and_edits_add_the_mark() {
        let sandbox = Sandbox::new("project-git", &[]);
        let repo = repo_with_one_commit(&sandbox);
        let json = workspace_json(&repo, None);
        assert_eq!(rendered(&sandbox, &json), "📁 repo (trunk)");

        std::fs::write(repo.join("untracked.txt"), "new\n").unwrap();
        assert_eq!(
            rendered(&sandbox, &json),
            "📁 repo (trunk)",
            "untracked files do not count"
        );

        std::fs::write(repo.join("tracked.txt"), "two\n").unwrap();
        assert_eq!(rendered(&sandbox, &json), "📁 repo (trunk*)");
    }

    #[test]
    fn subdirectory_of_a_repo_uses_that_repo() {
        let sandbox = Sandbox::new("project-subdir", &[]);
        let repo = repo_with_one_commit(&sandbox);
        let nested = repo.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(
            rendered(&sandbox, &workspace_json(&nested, None)),
            "📁 src (trunk)"
        );
    }

    #[test]
    fn outside_a_repo_only_the_folder_is_shown() {
        let sandbox = Sandbox::new("project-plain", &[]);
        let plain = sandbox.dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(git_state(&plain.display().to_string()), None);
        assert_eq!(
            rendered(&sandbox, &workspace_json(&plain, None)),
            "📁 plain"
        );
        let missing = sandbox.dir.join("missing");
        assert_eq!(
            rendered(&sandbox, &workspace_json(&missing, None)),
            "📁 missing"
        );
    }

    #[test]
    fn project_dir_supplies_the_branch_when_the_current_dir_has_none() {
        let sandbox = Sandbox::new("project-fallback", &[]);
        let repo = repo_with_one_commit(&sandbox);
        let plain = sandbox.dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(
            rendered(&sandbox, &workspace_json(&plain, Some(&repo))),
            "📁 plain (trunk)"
        );
    }

    #[test]
    fn cwd_is_used_when_the_workspace_is_absent() {
        let sandbox = Sandbox::new("project-cwd", &[]);
        let repo = repo_with_one_commit(&sandbox);
        let json = serde_json::json!({"cwd": repo}).to_string();
        assert_eq!(rendered(&sandbox, &json), "📁 repo (trunk)");
        assert_eq!(rendered(&sandbox, "{}"), "📁 -");
    }
}
