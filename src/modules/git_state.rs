use crate::config::Reader;
use crate::context::Context;
use crate::files::read_file;
use crate::format::{self, Value};
use crate::git::{Repo, State};
use crate::modules::Verdict;
use crate::segment::Segment;

struct Settings<'a> {
    rebase: &'a str,
    merge: &'a str,
    revert: &'a str,
    cherry_pick: &'a str,
    bisect: &'a str,
    am: &'a str,
    am_or_rebase: &'a str,
    style: &'a str,
    format: &'a str,
}

fn read<'a>(reader: &Reader<'a, '_>) -> Settings<'a> {
    Settings {
        rebase: reader.str("rebase", "REBASING"),
        merge: reader.str("merge", "MERGING"),
        revert: reader.str("revert", "REVERTING"),
        cherry_pick: reader.str("cherry_pick", "CHERRY-PICKING"),
        bisect: reader.str("bisect", "BISECTING"),
        am: reader.str("am", "AM"),
        am_or_rebase: reader.str("am_or_rebase", "AM/REBASE"),
        style: reader.str("style", "bold yellow"),
        format: reader.str(
            "format",
            "\\([$state( $progress_current/$progress_total)]($style)\\) ",
        ),
    }
}

fn progress(repo: &Repo) -> Option<(usize, usize)> {
    let number = |path: &str| {
        read_file(&repo.git_dir.join(path))?
            .trim()
            .parse::<usize>()
            .ok()
    };
    if repo.git_dir.join("rebase-merge/msgnum").exists() {
        number("rebase-merge/msgnum").zip(number("rebase-merge/end"))
    } else {
        number("rebase-apply/next").zip(number("rebase-apply/last"))
    }
}

pub fn detect(ctx: &Context) -> Verdict {
    if ctx.repo().is_some_and(|repo| repo.state.is_some()) {
        Verdict::Ready
    } else {
        Verdict::Hidden
    }
}

pub fn render(ctx: &Context) -> Option<Vec<Segment>> {
    let settings = ctx.config.module("git_state", read);
    let repo = ctx.repo()?;
    let (label, has_progress) = match repo.state? {
        State::Merge => (settings.merge, false),
        State::Revert | State::RevertSequence => (settings.revert, false),
        State::CherryPick | State::CherryPickSequence => (settings.cherry_pick, false),
        State::Bisect => (settings.bisect, false),
        State::ApplyMailbox => (settings.am, true),
        State::ApplyMailboxRebase => (settings.am_or_rebase, true),
        State::Rebase | State::RebaseInteractive => (settings.rebase, true),
    };
    let progress = has_progress.then(|| progress(repo)).flatten();
    let number = |variable: &str| match variable {
        "progress_current" => progress.map(|(current, _)| current.to_string()),
        "progress_total" => progress.map(|(_, total)| total.to_string()),
        _ => None,
    };
    format::render(
        settings.format,
        ctx.palette(),
        &|variable| match variable {
            "state" => Some(format::styled(
                label,
                settings.style,
                ctx.palette(),
                &number,
            )),
            _ => number(variable).map(Value::Text),
        },
        &|variable| (variable == "style").then(|| settings.style.to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use crate::testing::{ModuleRenderer, TempDir, git};

    fn render(files: &[(&str, &str)], config: &str) -> io::Result<Option<String>> {
        let dir = TempDir::new()?;
        git(dir.path(), &["init"]);
        for (file, content) in files {
            let path = dir.path().join(".git").join(file);
            fs::create_dir_all(path.parent().unwrap_or(dir.path()))?;
            fs::write(path, content)?;
        }
        Ok(ModuleRenderer::new("git_state")
            .path(dir.path())
            .config(&format!("[git_state]\n{config}"))
            .collect())
    }

    #[test]
    fn idle_repository_is_hidden() -> io::Result<()> {
        assert_eq!(render(&[], "")?, None);
        Ok(())
    }

    #[test]
    fn states_have_labels() -> io::Result<()> {
        for (file, label) in [
            ("MERGE_HEAD", "MERGING"),
            ("REVERT_HEAD", "REVERTING"),
            ("CHERRY_PICK_HEAD", "CHERRY-PICKING"),
            ("BISECT_LOG", "BISECTING"),
            ("rebase-apply/applying", "AM"),
            ("rebase-apply/x", "AM/REBASE"),
            ("rebase-merge/x", "REBASING"),
        ] {
            assert_eq!(
                render(&[(file, "")], "")?,
                Some(format!("(\x1b[1;33m{label}\x1b[0m) "))
            );
        }
        Ok(())
    }

    #[test]
    fn progress_is_shown() -> io::Result<()> {
        assert_eq!(
            render(
                &[("rebase-merge/msgnum", "2\n"), ("rebase-merge/end", "5\n")],
                ""
            )?
            .as_deref(),
            Some("(\x1b[1;33mREBASING 2/5\x1b[0m) ")
        );
        assert_eq!(
            render(
                &[("rebase-apply/next", "1"), ("rebase-apply/last", "3")],
                "am_or_rebase = \"$progress_total\"\nformat = \"$state\""
            )?
            .as_deref(),
            Some("3")
        );
        Ok(())
    }

    #[test]
    fn empty_label_hides_the_condition() -> io::Result<()> {
        assert_eq!(
            render(
                &[("MERGE_HEAD", "")],
                "merge = \"\"\nformat = \"(x$state)\""
            )?,
            None
        );
        Ok(())
    }
}
