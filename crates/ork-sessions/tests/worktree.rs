use std::fs;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicU32, Ordering};

use ork_sessions::{
    LinkedWorktree, branch, broken_worktree, in_main_worktree, linked_worktree, worktree,
};

static NEXT: AtomicU32 = AtomicU32::new(0);

#[test]
fn only_a_registered_linked_worktree_of_a_non_bare_repository_has_a_main_worktree() {
    let root = std::env::temp_dir().join(format!(
        "ork-place-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let main = root.join("main");
    let linked = root.join("linked");
    let copied = root.join("copied");
    let linked_symlink = root.join("linked-symlink");
    let forged = root.join("forged");
    let forged_own = root.join("forged-own");
    let sub = main.join("sub");
    let bare = root.join("bare.git");
    let own = main.join(".git/worktrees/linked");
    let module = main.join(".git/modules/sub");
    for dir in [
        &own,
        &module,
        &linked.join("src"),
        &copied,
        &linked_symlink,
        &forged,
        &forged_own,
        &sub,
        &bare,
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    let git_pointer = format!("gitdir: {}\n", own.display());
    fs::write(linked.join(".git"), &git_pointer).unwrap();
    fs::write(copied.join(".git"), &git_pointer).unwrap();
    symlink(main.join(".git"), linked_symlink.join(".git")).unwrap();
    fs::write(own.join("commondir"), "../..\n").unwrap();
    fs::write(
        own.join("gitdir"),
        format!("{}\n", linked.join(".git").display()),
    )
    .unwrap();
    fs::write(sub.join(".git"), format!("gitdir: {}\n", module.display())).unwrap();
    fs::write(module.join("config"), "[core]\n\tworktree = ../../../sub\n").unwrap();
    fs::write(
        forged.join(".git"),
        format!("gitdir: {}\n", forged_own.display()),
    )
    .unwrap();
    fs::write(
        forged_own.join("commondir"),
        format!("{}\n", main.join(".git").display()),
    )
    .unwrap();
    fs::write(
        forged_own.join("gitdir"),
        format!("{}\n", forged.join(".git").display()),
    )
    .unwrap();

    for not_linked in [&root, &main, &sub, &bare, &copied, &linked_symlink, &forged] {
        assert_eq!(linked_worktree(not_linked), None, "{not_linked:?}");
    }
    assert_eq!(
        in_main_worktree(&copied),
        fs::canonicalize(&copied).unwrap()
    );
    assert_eq!(
        linked_worktree(&linked.join("src")),
        Some(LinkedWorktree {
            worktree: fs::canonicalize(&linked).unwrap(),
            main: fs::canonicalize(&main).unwrap(),
            git_dir: fs::canonicalize(&own).unwrap(),
        })
    );

    fs::write(main.join(".git/config"), "[core]\n\tbare = true\n").unwrap();
    assert_eq!(linked_worktree(&linked), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn checked_out_branches_are_read_from_head_without_git() {
    let root = std::env::temp_dir().join(format!(
        "ork-branch-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let main = root.join("main");
    let linked = root.join("linked");
    let copied = root.join("copied");
    let own = main.join(".git/worktrees/linked");
    for dir in [&own, &linked, &copied] {
        fs::create_dir_all(dir).unwrap();
    }
    let pointer = format!("gitdir: {}\n", own.display());
    fs::write(linked.join(".git"), &pointer).unwrap();
    fs::write(copied.join(".git"), &pointer).unwrap();
    fs::write(own.join("commondir"), "../..\n").unwrap();
    fs::write(
        own.join("gitdir"),
        format!("{}\n", linked.join(".git").display()),
    )
    .unwrap();

    assert_eq!(branch(&root), None);
    assert_eq!(branch(&main), None);

    fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(own.join("HEAD"), "ref: refs/heads/feat/herdr-labels\n").unwrap();
    assert_eq!(branch(&main).as_deref(), Some("main"));
    assert_eq!(branch(&linked).as_deref(), Some("feat/herdr-labels"));
    assert_eq!(branch(&copied), None);

    fs::write(
        own.join("HEAD"),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4\n",
    )
    .unwrap();
    assert_eq!(branch(&linked), None);

    fs::write(main.join(".git/config"), "[core]\n\tbare = true\n").unwrap();
    assert_eq!(branch(&main), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn separate_git_dir_keeps_project_and_branch_unless_core_worktree_leads_elsewhere() {
    let root = std::env::temp_dir().join(format!(
        "ork-sep-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let (checkout, sep_git, wrong) = (
        root.join("checkout"),
        root.join("sep.git"),
        root.join("wrong"),
    );
    for dir in [&checkout.join("src"), &sep_git, &wrong] {
        fs::create_dir_all(dir).unwrap();
    }
    let pointer = format!("gitdir: {}\n", sep_git.display());
    fs::write(checkout.join(".git"), &pointer).unwrap();
    fs::write(wrong.join(".git"), &pointer).unwrap();
    fs::write(
        sep_git.join("config"),
        "[core]\n\trepositoryformatversion = 0\n",
    )
    .unwrap();
    fs::write(sep_git.join("HEAD"), "ref: refs/heads/topic\n").unwrap();

    let (real_checkout, real_sep) = (
        fs::canonicalize(&checkout).unwrap(),
        fs::canonicalize(&sep_git).unwrap(),
    );
    assert_eq!(linked_worktree(&checkout), None);
    assert_eq!(worktree(&checkout.join("src")), real_checkout);
    assert_eq!(in_main_worktree(&checkout), real_sep);
    assert_eq!(branch(&checkout).as_deref(), Some("topic"));

    // Once `core.worktree` names `checkout`, `checkout` still counts while `wrong` does not.
    fs::write(
        sep_git.join("config"),
        format!("[core]\n\tworktree = {}\n", real_checkout.display()),
    )
    .unwrap();
    assert_eq!(branch(&checkout).as_deref(), Some("topic"));
    assert_eq!(branch(&wrong), None);
    assert_eq!(worktree(&wrong), fs::canonicalize(&wrong).unwrap());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn untrusted_dot_git_inside_an_outer_repository_never_falls_back_to_outer_project() {
    let root = std::env::temp_dir().join(format!(
        "ork-nested-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let outer = root.join("project-a");
    let copied_b = outer.join("copied-b");
    let sub = copied_b.join("src");
    fs::create_dir_all(outer.join(".git")).unwrap();
    fs::create_dir_all(&sub).unwrap();
    fs::write(outer.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(copied_b.join(".git"), "gitdir: /nonexistent/worktree\n").unwrap();

    let (real_b, real_sub) = (
        fs::canonicalize(&copied_b).unwrap(),
        fs::canonicalize(&sub).unwrap(),
    );
    assert_eq!(worktree(&copied_b), real_b);
    assert_eq!(in_main_worktree(&copied_b), real_b);
    assert_eq!(worktree(&sub), real_sub);
    assert_eq!(in_main_worktree(&sub), real_sub);
    assert_eq!(linked_worktree(&copied_b), None);
    assert_eq!(branch(&copied_b), None);
    assert_eq!(broken_worktree(&sub), Some(real_b));
    assert_eq!(broken_worktree(&outer), None);
    let _ = fs::remove_dir_all(&root);
}
