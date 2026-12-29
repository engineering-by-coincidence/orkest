//! The tests of the adapters, which are written in what their host application takes, not in Rust.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use crate::console::say;
use crate::context::Context;
use crate::process;

const MACOS_TESTS: &str = "adapters/macos/tests/run.sh";

pub(crate) fn test(context: &Context) -> bool {
    let javascript = javascript_tests(context, OsStr::new("node"));
    let is_macos = cfg!(target_os = "macos");
    let macos = macos_tests(context, is_macos, Path::new("xcrun"), MACOS_TESTS);
    javascript && macos
}

fn javascript_tests(context: &Context, node: &OsStr) -> bool {
    let files = test_files(&context.root);
    if files.is_empty() {
        return true;
    }
    if process::capture(context, node, &["--version"]).is_none() {
        if context.ci {
            say("test: node is not installed, so the adapter tests could not run");
            return false;
        }
        say("test: node is not installed; left out the adapter tests");
        return true;
    }
    let mut arguments = vec!["--test", "--test-concurrency=2"];
    arguments.extend(files.iter().map(String::as_str));
    process::run(context, node, &arguments, &[])
}

/// Every `adapters/<name>/tests/*.test.js`.
fn test_files(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for adapter in names(&root.join("adapters")) {
        let tests = format!("adapters/{adapter}/tests");
        let found = names(&root.join(&tests)).into_iter();
        let found = found.filter(|name| name.ends_with(".test.js"));
        files.extend(found.map(|name| format!("{tests}/{name}")));
    }
    files.sort();
    files
}

fn names(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect()
}

fn macos_tests(context: &Context, is_macos: bool, xcrun: &Path, script: &str) -> bool {
    if !is_macos {
        say("macos: left out (not macOS)");
        return true;
    }
    if process::capture(context, xcrun, &["--find", "swiftc"]).is_none() {
        say("macos: left out (xcrun swiftc is not available)");
        return true;
    }
    process::run_without(context, "sh", &[script], &[], &context.cargo_without)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::{javascript_tests, macos_tests};
    use crate::context::Context;

    #[test]
    fn adapter_tests_run_with_node_skip_locally_without_it_and_fail_in_ci() {
        let dir = std::env::temp_dir().join(format!("xtask-node-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let tests_dir = dir.join("adapters/herdr/tests");
        fs::create_dir_all(&tests_dir).unwrap();
        fs::write(tests_dir.join("sample.test.js"), "").unwrap();
        fs::write(tests_dir.join("helper.js"), "").unwrap();
        fs::create_dir_all(dir.join("adapters/other/tests")).unwrap();
        fs::write(dir.join("adapters/other/tests/more.test.js"), "").unwrap();

        let mut context = Context::capture();
        context.root.clone_from(&dir);
        context.ci = false;
        assert!(javascript_tests(&context, OsStr::new("/no/such/node")));

        context.ci = true;
        assert!(!javascript_tests(&context, OsStr::new("/no/such/node")));

        let seen = dir.join("seen-args");
        let fake_node = dir.join("fake-node");
        fs::write(
            &fake_node,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo v26.0.0; exit 0; fi\nprintf '%s\\n' \"$@\" > '{}'\n",
                seen.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake_node, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(javascript_tests(&context, fake_node.as_os_str()));
        assert_eq!(
            fs::read_to_string(&seen).unwrap(),
            "--test\n--test-concurrency=2\nadapters/herdr/tests/sample.test.js\nadapters/other/tests/more.test.js\n"
        );

        let failing_node = dir.join("failing-node");
        fs::write(
            &failing_node,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo v26.0.0; exit 0; fi\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&failing_node, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!javascript_tests(&context, failing_node.as_os_str()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn macos_adapter_tests_run_only_on_macos_with_xcrun() {
        let dir = std::env::temp_dir().join(format!("xtask-macos-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let ran = dir.join("ran");
        let ok_xcrun = dir.join("xcrun-ok");
        let bad_xcrun = dir.join("xcrun-bad");
        let pass_script = dir.join("pass.sh");
        let fail_script = dir.join("fail.sh");
        fs::write(&ok_xcrun, "#!/bin/sh\necho /usr/bin/swiftc\n").unwrap();
        fs::write(&bad_xcrun, "#!/bin/sh\nexit 1\n").unwrap();
        fs::write(
            &pass_script,
            format!("#!/bin/sh\necho ran >> '{}'\n", ran.display()),
        )
        .unwrap();
        fs::write(&fail_script, "#!/bin/sh\nexit 1\n").unwrap();
        for bin in [&ok_xcrun, &bad_xcrun] {
            fs::set_permissions(bin, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let context = Context::capture();
        let pass = pass_script.to_str().unwrap();
        let fail = fail_script.to_str().unwrap();

        assert!(macos_tests(&context, false, &ok_xcrun, pass));
        assert!(!ran.exists());
        assert!(macos_tests(&context, true, &bad_xcrun, pass));
        assert!(!ran.exists());
        assert!(macos_tests(
            &context,
            true,
            Path::new("/no/such/xcrun"),
            pass
        ));
        assert!(!ran.exists());

        assert!(macos_tests(&context, true, &ok_xcrun, pass));
        assert!(ran.exists());
        assert!(!macos_tests(&context, true, &ok_xcrun, fail));

        let _ = fs::remove_dir_all(&dir);
    }
}
