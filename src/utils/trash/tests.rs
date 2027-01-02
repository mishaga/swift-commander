use super::*;

#[test]
fn reason_is_the_sentence_inside_the_error() {
    let complaint = "2027-01-02 15:58:30.223 trash[65507:2001383] # Error attempting to move \
        /x/\"f\" to the trash folder, Error Domain=NSCocoaErrorDomain Code=513 \
        \"“\"f\"” couldn’t be moved to the trash because you don’t have permission to access it.\" \
        UserInfo={NSURL=file:///x/f, NSUnderlyingError=0x76b8c7cd50 {Error \
        Domain=NSOSStatusErrorDomain Code=-5000 \"afpAccessDenied\" UserInfo={}}}\n\
        Terminating due to errors.\n";
    assert_eq!(
        reason(complaint),
        Some(
            "“\"f\"” couldn’t be moved to the trash because you don’t have permission to access it."
        )
    );
}

#[test]
fn other_complaints_give_no_reason() {
    for complaint in ["", "dyld: no", "Error Domain=X Code=1 UserInfo={}"] {
        assert_eq!(reason(complaint), None, "{complaint}");
    }
}
