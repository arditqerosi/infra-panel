use super::*;
use flate2::{write::GzEncoder, Compression};

fn chart(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, content) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        archive.append_data(&mut header, name, content.as_bytes()).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

#[test]
fn finds_the_defaults_and_the_object_types() {
    let types = |name: &str| format!("apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata: {{ name: {name} }}\n");
    let contents = read(&chart(&[
        ("shop/values.yaml", "# copies\nreplicas: 1\n"),
        ("shop/charts/db/values.yaml", "other: 1\n"),
        ("shop/crds/a.yaml", &format!("{}---\n{}", types("a"), types("b"))),
        ("shop/charts/db/crds/c.yaml", &types("c")),
        ("shop/templates/crds/d.yaml", "{{ not yaml }}"),
        ("shop/crds/README.md", "text"),
    ]))
    .unwrap();
    assert_eq!(contents.defaults, "# copies\nreplicas: 1\n");
    let mut names: Vec<_> = contents.types.iter().map(|one| one["metadata"]["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["a", "b", "c"]);
    assert!(read(b"no chart").is_err());
}
