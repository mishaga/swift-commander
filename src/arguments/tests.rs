use super::*;

fn parsed(arguments: &[&str]) -> Result<Request, String> {
    parse(arguments.iter().map(OsString::from))
}

fn run(directory: Option<&str>) -> Result<Request, String> {
    Ok(Request::Run {
        directory: directory.map(OsString::from),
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
fn directory_need_not_be_utf8() {
    use std::os::unix::ffi::OsStringExt;
    let argument = OsString::from_vec(vec![b'a', 0xff]);
    let directory = Some(argument.clone());
    assert_eq!(
        parse([argument].into_iter()),
        Ok(Request::Run { directory })
    );
    let option = OsString::from_vec(vec![b'-', 0xff]);
    assert!(parse([option].into_iter()).is_err());
}
