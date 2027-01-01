use super::*;

fn parsed(arguments: &[&str]) -> Result<Request, String> {
    parse(arguments.iter().map(OsString::from))
}

fn run(directory: Option<&str>) -> Result<Request, String> {
    Ok(Request::Run {
        directory: directory.map(str::to_string),
    })
}

#[test]
fn arguments_are_recognised() {
    for (arguments, request) in [
        (&[][..], run(None)),
        (&["dir"], run(Some("dir"))),
        (&["--", "-v"], run(Some("-v"))),
        (&["-h"], Ok(Request::Help)),
        (&["dir", "--help"], Ok(Request::Help)),
        (&["-v"], Ok(Request::Version)),
        (&["--version"], Ok(Request::Version)),
        (&["--bogus"], Err("unknown option: --bogus".to_string())),
        (&["a", "b"], Err("unexpected argument: b".to_string())),
    ] {
        assert_eq!(parsed(arguments), request, "{arguments:?}");
    }
}

#[test]
fn argument_that_is_not_utf8_is_refused() {
    use std::os::unix::ffi::OsStringExt;
    let argument = OsString::from_vec(vec![b'a', 0xff]);
    assert!(parse([argument].into_iter()).is_err());
}
