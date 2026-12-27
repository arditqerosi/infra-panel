use super::encode;

#[test]
fn encodes_promql() {
    assert_eq!(
        encode("sum(rate(http_requests_total{job=\"api\"}[1m]))"),
        "sum%28rate%28http_requests_total%7Bjob%3D%22api%22%7D%5B1m%5D%29%29"
    );
}
