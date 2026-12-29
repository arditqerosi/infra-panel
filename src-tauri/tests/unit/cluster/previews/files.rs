use super::*;

#[test]
fn names_what_a_copy_would_be_refused() {
    let output = "\
v1:infra/web.yaml:4:  namespace: shop # ours
v1:infra/web.yaml:20:  namespace: \"shop\"
v1:infra/web.yaml:1:kind: Deployment
v1:infra/ingress.yaml:2:kind: Ingress
v1:infra/net.yml:2:kind: NetworkPolicy
v1:infra/own.yaml:2:kind: ScaledObject
v1:chart/web.yaml:4:  namespace: {{ .Release.Namespace }}
v1:infra/web.sh.yaml:4:  namespace: $PREVIEW_NAMESPACE
v1:docs/readme.md:4:kind: Ingress
";
    assert_eq!(problems(output, "v1"), [
        "infra/ingress.yaml is an Ingress: the app makes the address of a copy itself",
        "infra/net.yml is a NetworkPolicy: a copy may not make one",
        "infra/own.yaml is a ScaledObject: the key of a copy does not know this kind",
        "infra/web.yaml has the fixed namespace shop",
    ]);
}

#[test]
fn a_long_list_is_cut_and_says_so() {
    let output: String = (0..25).map(|n| format!("v:{n:02}.yaml:1:kind: Ingress\n")).collect();
    let found = problems(&output, "v");
    assert_eq!((found.len(), found.last().unwrap().as_str()), (21, "and 5 more"));
}

#[test]
fn a_path_that_is_not_there_is_never_fine() {
    assert_eq!(read(&format!("{MISSING}infra/typo\n{END}1\n"), "v").unwrap(), ["infra/typo is not in this branch, so nothing in it was looked at"]);
    assert_eq!(read(&format!("{END}1\n"), "v"), Some(Vec::new()));
    assert_eq!(read(&format!("{END}128\n"), "v"), None);
    assert_eq!(read("v:a.yaml:1:kind: Ingress\n", "v"), None);
}
