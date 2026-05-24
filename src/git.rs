use crate::utils::{AmError, DynError, Severity};
use git2::Repository;
use std::io::{self, Write};
use std::str;

pub enum GitResult {
    Clean,
    Conflicted { conflicted_files: usize },
    NothingToDo,
}

fn do_fetch<'a>(
    repo: &'a git2::Repository,
    tag: &str,
    aosp_url: &str,
) -> Result<git2::AnnotatedCommit<'a>, DynError> {
    let mut cb = git2::RemoteCallbacks::new();

    let mut remote = repo
        .find_remote(aosp_url)
        .or_else(|_| repo.remote_anonymous(aosp_url))?;

    cb.sideband_progress(|data| {
        print!("remote: {}", str::from_utf8(data).unwrap_or(""));
        io::stdout().flush().unwrap();
        true
    });

    cb.update_tips(|refname, a, b| {
        if a.is_zero() {
            println!("[new]     {:20} {}", b, refname);
        } else {
            println!("[updated] {:10}..{:10} {}", a, b, refname);
        }
        true
    });

    cb.transfer_progress(|stats| {
        if stats.received_objects() == stats.total_objects() {
            print!(
                "{}Resolving deltas {}/{}\r",
                termion::clear::CurrentLine,
                stats.indexed_deltas(),
                stats.total_deltas()
            );
        } else if stats.total_objects() > 0 {
            print!(
                "{}Received {}/{} objects ({}) in {} bytes\r",
                termion::clear::CurrentLine,
                stats.received_objects(),
                stats.total_objects(),
                stats.indexed_objects(),
                stats.received_bytes()
            );
        }
        io::stdout().flush().unwrap();
        true
    });

    let mut fo = git2::FetchOptions::new();
    fo.remote_callbacks(cb);

    // Fetch the specific tag ref
    let refspec = format!("refs/tags/{}:refs/tags/{}", tag, tag);
    remote.download(&[refspec.as_str()], Some(&mut fo))?;

    {
        let stats = remote.stats();
        if stats.local_objects() > 0 {
            println!(
                "{}\rReceived {}/{} objects in {} bytes (used {} local objects)",
                termion::clear::CurrentLine,
                stats.indexed_objects(),
                stats.total_objects(),
                stats.received_bytes(),
                stats.local_objects()
            );
        } else {
            println!(
                "{}\rReceived {}/{} objects in {} bytes",
                termion::clear::CurrentLine,
                stats.indexed_objects(),
                stats.total_objects(),
                stats.received_bytes()
            );
        }
    }

    remote.disconnect()?;
    remote.update_tips(
        None,
        git2::RemoteUpdateFlags::UPDATE_FETCHHEAD,
        git2::AutotagOption::Unspecified,
        None,
    )?;

    let fetch_head = repo.find_reference("FETCH_HEAD")?;
    Ok(repo.reference_to_annotated_commit(&fetch_head)?)
}

fn normal_merge(
    repo: &Repository,
    local: &git2::AnnotatedCommit,
    remote: &git2::AnnotatedCommit,
    tag: &str,
    aosp_url: &str,
) -> Result<GitResult, git2::Error> {
    let local_tree = repo.find_commit(local.id())?.tree()?;
    let remote_tree = repo.find_commit(remote.id())?.tree()?;
    let ancestor = repo
        .find_commit(repo.merge_base(local.id(), remote.id())?)?
        .tree()?;

    let mut idx = repo.merge_trees(&ancestor, &local_tree, &remote_tree, None)?;

    if idx.has_conflicts() {
        repo.checkout_index(Some(&mut idx), None)?;
        return Ok(GitResult::Conflicted {
            conflicted_files: idx.conflicts()?.count(),
        });
    }

    if idx.is_empty() {
        return Ok(GitResult::NothingToDo);
    }

    let result_tree = repo.find_tree(idx.write_tree_to(repo)?)?;
    let msg = format!("Merge tag '{}' of {} into HEAD", tag, aosp_url);
    let sig = repo.signature()?;
    let local_commit = repo.find_commit(local.id())?;
    let remote_commit = repo.find_commit(remote.id())?;

    repo.commit(
        Some("HEAD"),
        &sig,
        &sig,
        &msg,
        &result_tree,
        &[&local_commit, &remote_commit],
    )?;

    repo.checkout_head(None)?;
    Ok(GitResult::Clean)
}

pub fn is_conflicted(git_path: &str) -> Result<GitResult, DynError> {
    let repo = match Repository::open(git_path) {
        Ok(r) => r,
        Err(e) => {
            return Err(Box::new(AmError {
                severity: Severity::Warning,
                message: format!("couldn't open git repo at '{}': {}", git_path, e),
            }))
        }
    };

    let idx = repo.index()?;
    if idx.has_conflicts() {
        Ok(GitResult::Conflicted {
            conflicted_files: idx.conflicts()?.count(),
        })
    } else {
        Ok(GitResult::Clean)
    }
}

pub fn pull(git_path: &str, aosp_url: &str, tag: &str) -> Result<GitResult, DynError> {
    let repo = match Repository::open(git_path) {
        Ok(r) => r,
        Err(e) => {
            return Err(Box::new(AmError {
                severity: Severity::Warning,
                message: format!("couldn't open git repo at '{}': {}", git_path, e),
            }))
        }
    };

    let fetch_commit = do_fetch(&repo, tag, aosp_url)?;
    let analysis = repo.merge_analysis(&[&fetch_commit])?;

    if analysis.0.is_normal() || analysis.0.is_fast_forward() {
        let head_commit = repo.reference_to_annotated_commit(&repo.head()?)?;
        Ok(normal_merge(&repo, &head_commit, &fetch_commit, tag, aosp_url)?)
    } else {
        Ok(GitResult::NothingToDo)
    }
}
