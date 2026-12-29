use super::*;

#[test]
fn reads_who_is_connected() {
    let state = read(
        "running=yes\nat_boot=yes\nsince=1798500000\nrules=yes\nTITLE,OpenVPN 2.6.14\nHEADER,CLIENT_LIST,Common Name\nCLIENT_LIST,dev1,198.51.100.4:51820,10.8.0.2,,100,200,2026-12-29 03:00:00,1798500100,UNDEF,0,0,AES-256-GCM\nCLIENT_LIST,UNDEF,198.51.100.9:1,,,0,0,2026-12-29 03:00:00,1798500100,UNDEF,1,1,\nEND",
    );
    assert!(state.running && state.at_boot && state.rules && !state.gone);
    assert_eq!(state.since, Some(1798500000));
    let connected = state.connected.unwrap();
    assert_eq!(connected.len(), 1);
    assert_eq!((connected[0].device_id.as_str(), connected[0].address.as_str(), connected[0].since), ("dev1", "10.8.0.2", Some(1798500100)));
}

#[test]
fn no_answer_is_not_nobody() {
    assert_eq!(read("running=yes\nCLIENT_LIST,dev1,a,b,,1,2,x,3,").connected, None);
    assert_eq!(read("END").connected, Some(vec![]));
    assert!(read("gone=yes").gone);
}
