use super::*;

fn net(text: &str) -> Net {
    Net::parse(text).unwrap()
}

#[test]
fn the_network_of_an_address() {
    assert_eq!(net("10.0.0.3/24").network(), net("10.0.0.0/24"));
    assert_eq!(net("10.0.0.3").network(), net("10.0.0.3/32"));
    assert_eq!(net("10.0.0.3/0").network(), net("0.0.0.0/0"));
}

#[test]
fn the_mask_of_a_range() {
    let masks = ["10.0.0.0/8", "10.0.0.0/20", "10.0.0.1", "0.0.0.0/0"].map(|text| net(text).mask().to_string());
    assert_eq!(masks, ["255.0.0.0", "255.255.240.0", "255.255.255.255", "0.0.0.0"]);
}

#[test]
fn ranges_overlap_in_both_directions() {
    assert!(net("10.0.0.0/8").overlaps(&net("10.8.0.0/24")) && net("10.8.0.0/24").overlaps(&net("10.0.0.0/8")));
    assert!(!net("10.8.0.0/24").overlaps(&net("10.8.1.0/24")));
}
