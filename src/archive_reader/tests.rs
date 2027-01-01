use super::*;
use crate::test_support::{TempDir, tool};

fn open(path: &str) -> ArchiveReader {
    ArchiveReader::open(path).unwrap_or_else(|_| panic!("cannot open {path}"))
}

fn names(reader: &ArchiveReader, inner: &str) -> Vec<String> {
    reader.list(inner).into_iter().map(|i| i.name).collect()
}

/// `a.txt`, `with space.txt`, `empty/` and `sub/b.txt`.
fn sample(dir: &TempDir) -> String {
    dir.file("in/a.txt", "AAA");
    dir.file("in/with space.txt", "S");
    dir.file("in/sub/b.txt", "B");
    dir.dir("in/empty");
    dir.join("in")
}

fn check_sample(dir: &TempDir, path: &str) {
    let reader = open(path);
    assert_eq!(
        names(&reader, ""),
        ["..", "empty", "sub", "a.txt", "with space.txt"]
    );
    assert_eq!(names(&reader, "sub"), ["..", "b.txt"]);
    assert_eq!(names(&reader, "no such"), [".."]);
    assert_eq!(reader.list("")[3].size, 3);
    assert_eq!(reader.list("sub")[1].size, 1);
    assert_eq!(reader.read("with space.txt").as_deref(), Ok(&b"S"[..]));
    assert_eq!(
        reader.read("no such"),
        Err("could not read no such".to_string())
    );

    let out = TempDir::new();
    assert_eq!(reader.extract("sub/b.txt", &out.join("b"), false), None);
    assert_eq!(fs::read_to_string(out.join("b")).unwrap(), "B");
    assert_eq!(reader.extract("sub", &out.join("sub"), true), None);
    assert_eq!(fs::read_to_string(out.join("sub/b.txt")).unwrap(), "B");
    assert_eq!(reader.extract("empty", &out.join("empty"), true), None);
    assert!(fs_util::is_directory(&out.join("empty")));
    // A directory nothing came out for is an empty one.
    assert_eq!(reader.extract("no such", &out.join("made"), true), None);
    assert!(fs_util::is_directory(&out.join("made")));
    assert_eq!(
        reader.extract("no such", &out.join("x"), false).as_deref(),
        Some("could not extract no such")
    );
    assert_eq!(
        reader
            .extract("a.txt", &out.join("no/dir"), false)
            .as_deref(),
        Some("cannot write dir")
    );
    assert_eq!(
        reader
            .extract("no such", &out.join("no/dir"), true)
            .as_deref(),
        Some("cannot create dir")
    );
    assert_eq!(reader.path, dir.join(&paths::last_component(path)));
}

#[test]
fn zip_archive() {
    let dir = TempDir::new();
    tool(&sample(&dir), "zip", &["-qr", "../x.zip", "."]);
    check_sample(&dir, &dir.join("x.zip"));
}

#[test]
fn compressed_tar_archive() {
    let dir = TempDir::new();
    let input = sample(&dir);
    tool(
        &input,
        "tar",
        &[
            "-czf",
            "../x.tgz",
            "a.txt",
            "with space.txt",
            "sub",
            "empty",
        ],
    );
    check_sample(&dir, &dir.join("x.tgz"));
}

#[test]
fn tar_archive_with_dot_prefixed_names() {
    let dir = TempDir::new();
    tool(&sample(&dir), "tar", &["-cf", "../x.tar", "."]);
    check_sample(&dir, &dir.join("x.tar"));
    assert_eq!(open(&dir.join("x.tar")).prefix, "./");
}

#[test]
fn links_inside_a_tar() {
    let dir = TempDir::new();
    dir.file("in/a", "data");
    fs::hard_link(dir.join("in/a"), dir.join("in/hard")).unwrap();
    dir.symlink("nowhere", "in/soft");
    tool(
        &dir.join("in"),
        "tar",
        &["-cf", "../x.tar", "a", "hard", "soft"],
    );
    let reader = open(&dir.join("x.tar"));

    assert_eq!(names(&reader, ""), ["..", "a", "hard", "soft"]);
    assert_eq!(reader.list("")[2].size, 4);
    assert_eq!(reader.read("hard").as_deref(), Ok(&b"data"[..]));
    assert_eq!(reader.extract("hard", &dir.join("out"), false), None);
    assert_eq!(fs::read_to_string(dir.join("out")).unwrap(), "data");
    assert_eq!(reader.extract("soft", &dir.join("link"), false), None);
    assert!(fs::symlink_metadata(dir.join("link")).unwrap().is_symlink());
}

#[test]
fn files_that_cannot_be_opened() {
    let dir = TempDir::new();
    for (name, not_archive) in [("x.txt", true), ("x.zip", false), ("x.tar", false)] {
        let failure = ArchiveReader::open(&dir.file(name, "garbage"))
            .err()
            .unwrap();
        assert_eq!(matches!(failure, OpenFailure::NotArchive), not_archive);
        assert_eq!(matches!(failure, OpenFailure::Unreadable), !not_archive);
    }
}

#[test]
fn suffix_decides_the_kind_and_the_required_tool() {
    for (name, required) in [
        ("X.ZIP", Some("unzip")),
        ("x.tar.zst", Some("tar")),
        ("x.7z", Some("bsdtar")),
        ("x.rar", Some("bsdtar")),
        ("x.gz", None),
    ] {
        let kind = Kind::of(name);
        assert_eq!(kind.map(Kind::required), required, "{name}");
        if let Some(kind) = kind {
            let tools = kind.backends().iter().map(Backend::program);
            assert!(tools.into_iter().any(|t| Some(t) == required));
        }
    }
}

#[test]
fn both_tar_layouts_are_parsed() {
    for line in [
        "-rw-r--r--  0 me wheel     6 12 Aug 16:31 t/a b.txt",
        "-rw-r--r-- me/wheel        6 2026-08-12 16:31 t/a b.txt",
    ] {
        let entry = parse_tar_line(line).unwrap();
        assert_eq!((entry.inner.as_str(), entry.size), ("t/a b.txt", 6));
        assert!(!entry.is_dir && entry.link_to.is_none());
    }
}

#[test]
fn special_tar_members() {
    let dir = parse_tar_line("drwxr-xr-x me/wheel 0 2026-08-12 16:31 ./t/").unwrap();
    assert_eq!((dir.inner.as_str(), dir.stored.as_str()), ("t", "./t/"));
    assert!(dir.is_dir);

    let link = parse_tar_line("lrwxr-xr-x me/wheel 0 2026-08-12 16:31 l -> a").unwrap();
    assert_eq!(link.inner, "l");

    for target in ["./a", "'./a'"] {
        let line = format!("hrw-r--r-- me/wheel 0 2026-08-12 16:31 h link to {target}");
        assert_eq!(parse_tar_line(&line).unwrap().link_to.as_deref(), Some("a"));
    }

    for line in [
        "crw-r--r--  0 me wheel  1, 3 12 Aug 16:31 dev/null",
        "crw-r--r--  0 me wheel  1,3 12 Aug 16:31 dev/null",
    ] {
        let device = parse_tar_line(line).unwrap();
        assert_eq!((device.inner.as_str(), device.size), ("dev/null", 0));
    }
}

#[test]
fn tar_chatter_is_skipped() {
    for line in [
        "",
        "tar: something went wrong",
        "?rw-r--r-- me/wheel 0 2026-08-12 16:31 x",
        "-rw-r--r--  0 me wheel 6 12 Aug", // no name
    ] {
        assert!(parse_tar_line(line).is_none(), "{line}");
    }
}

#[test]
fn metadata_and_escaping_members_are_hidden() {
    let entry = |stored: &str, link_to: Option<&str>| Entry {
        stored: stored.to_string(),
        inner: normalise(stored),
        size: 1,
        is_dir: false,
        link_to: link_to.map(str::to_string),
    };
    let entries = [
        entry("pax_global_header", None),
        entry("PaxHeaders.1/x", None),
        entry("d/PaxHeader/x", None),
        entry("../escape", None),
        entry("./", None),
        entry("good", None),
        entry("dangling", Some("outside")),
    ];
    let reader = ArchiveReader::new("", Backend::Unzip, &entries);
    assert_eq!(names(&reader, ""), ["..", "dangling", "good"]);
    assert!(reader.links.is_empty());
}

/// Names that mean something to the pattern matching or the option parsing of
/// the tools.
const AWKWARD: [&str; 6] = ["a[1].txt", "a1.txt", "st*r", "^x$", "back\\slash", "-dash"];

fn check_awkward(path: &str) {
    let reader = open(path);
    let out = TempDir::new();
    for (i, name) in AWKWARD.into_iter().enumerate() {
        let content = Ok(name.as_bytes());
        assert_eq!(reader.read(name).as_deref(), content, "{path}");
        let dest = out.join(&i.to_string());
        assert_eq!(reader.extract(name, &dest, false), None, "{path}: {name}");
        assert_eq!(fs::read_to_string(dest).unwrap(), name);
    }
    assert_eq!(reader.extract("d[1]", &out.join("d"), true), None);
    assert_eq!(fs::read_to_string(out.join("d/in")).unwrap(), "right");
}

#[test]
fn awkward_names_are_taken_literally() {
    let dir = TempDir::new();
    for name in AWKWARD {
        dir.file(&format!("in/{name}"), name);
    }
    dir.file("in/d[1]/in", "right");
    dir.file("in/d1/in", "wrong");
    let input = dir.join("in");
    tool(&input, "zip", &["-qr", "../x.zip", "."]);
    tool(&input, "tar", &["-cf", "../x.tar", "."]);
    check_awkward(&dir.join("x.zip"));
    check_awkward(&dir.join("x.tar"));
}

#[test]
fn archive_whose_own_name_is_a_pattern_is_opened() {
    let dir = TempDir::new();
    dir.file("in/right", "");
    dir.file("in/wrong", "");
    tool(&dir.join("in"), "zip", &["-q", "../x[1].zip", "right"]);
    tool(&dir.join("in"), "zip", &["-q", "../x1.zip", "wrong"]);
    let reader = open(&dir.join("x[1].zip"));
    assert_eq!(names(&reader, ""), ["..", "right"]);
    assert_eq!(reader.read("right"), Ok(Vec::new()));
    assert_eq!(reader.extract("right", &dir.join("out"), false), None);
}

#[test]
fn member_called_like_an_option_runs_nothing() {
    let dir = TempDir::new();
    let marker = dir.join("pwned");
    for option in ["--to-command", "--use-compress-program"] {
        // A slash would make directories of it, hence the relative name.
        let name = format!("{option}=touch pwned");
        dir.file(&format!("in/{name}"), "data");
        let input = dir.join("in");
        tool(&input, "tar", &["-cf", "../x.tar", "--", &name]);
        let reader = open(&dir.join("x.tar"));
        assert_eq!(reader.read(&name).as_deref(), Ok(&b"data"[..]));
        let dest = dir.join(option);
        assert_eq!(reader.extract(&name, &dest, false), None);
        assert_eq!(fs::read_to_string(dest).unwrap(), "data");
    }
    assert!(!fs_util::exists(&marker) && !fs_util::exists("pwned"));
}

#[test]
fn password_is_not_waited_for() {
    let dir = TempDir::new();
    dir.file("in/a", "secret");
    tool(&dir.join("in"), "zip", &["-q", "-P", "pw", "../x.zip", "a"]);
    let reader = open(&dir.join("x.zip"));
    let problem = "a is password-protected";
    assert_eq!(reader.read("a"), Err(problem.to_string()));
    let dest = dir.join("out");
    assert_eq!(reader.extract("a", &dest, false).as_deref(), Some(problem));
    assert!(!fs_util::exists(&dest));
}

#[test]
fn damaged_member_is_not_extracted() {
    let dir = TempDir::new();
    dir.file("in/d/a", "ABCDEFGH");
    tool(&dir.join("in"), "zip", &["-q0r", "../x.zip", "d"]);
    let mut bytes = fs::read(dir.join("x.zip")).unwrap();
    let at = bytes.windows(8).position(|w| w == b"ABCDEFGH").unwrap();
    bytes[at] = b'X';
    let reader = open(&dir.file("x.zip", bytes));
    for (inner, is_dir) in [("d/a", false), ("d", true)] {
        let dest = dir.join("out");
        let problem = format!("could not extract {}", paths::last_component(inner));
        assert_eq!(reader.extract(inner, &dest, is_dir), Some(problem));
        assert!(!fs_util::exists(&dest));
    }
}

#[test]
fn zip_with_something_in_front_is_read() {
    let dir = TempDir::new();
    dir.file("in/a", "data");
    tool(&dir.join("in"), "zip", &["-q", "../x.zip", "a"]);
    let mut bytes = b"#!/bin/sh\n".to_vec();
    bytes.extend(fs::read(dir.join("x.zip")).unwrap());
    let reader = open(&dir.file("x.zip", bytes));
    assert_eq!(reader.read("a").as_deref(), Ok(&b"data"[..]));
    assert_eq!(reader.extract("a", &dir.join("out"), false), None);
}

#[test]
fn directory_brings_the_targets_of_its_hard_links() {
    let dir = TempDir::new();
    dir.file("in/one/a", "data");
    dir.dir("in/two");
    fs::hard_link(dir.join("in/one/a"), dir.join("in/two/b")).unwrap();
    tool(&dir.join("in"), "tar", &["-cf", "../x.tar", "one", "two"]);
    let reader = open(&dir.join("x.tar"));
    assert_eq!(reader.extract("two", &dir.join("out"), true), None);
    assert_eq!(fs::read_to_string(dir.join("out/b")).unwrap(), "data");
    assert!(!fs_util::exists(&dir.join("out/a")));
}

#[test]
fn pipe_called_like_an_archive_is_not_opened() {
    let dir = TempDir::new();
    tool(&dir.path(), "mkfifo", &["x.tar"]);
    let failure = ArchiveReader::open(&dir.join("x.tar")).err().unwrap();
    assert!(matches!(failure, OpenFailure::Unreadable));
}

#[test]
fn printed_names_are_unescaped() {
    for (printed, name) in [
        (r"a\\b", r"a\b"),
        (r"\320\277.txt", "п.txt"),
        (r"a\nb\tc", "a\nb\tc"),
        (r"\a\b\v\f\r", "\x07\x08\x0b\x0c\r"),
        (r"odd\q\", r"odd\q\"),
    ] {
        assert_eq!(unescape(printed), name);
    }
}
