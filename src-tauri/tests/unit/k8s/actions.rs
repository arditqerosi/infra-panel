use super::*;
use k8s_openapi::api::batch::v1::JobSpec;
use k8s_openapi::api::core::v1::PodTemplateSpec;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;

#[test]
fn a_job_copy_drops_what_the_controller_added() {
    let labels = |extra: &str| {
        Some(
            [
                ("app".to_string(), "migrate".to_string()),
                (extra.to_string(), "abc".to_string()),
            ]
            .into_iter()
            .collect(),
        )
    };
    let old = Job {
        metadata: ObjectMeta {
            name: Some("migrate".into()),
            namespace: Some("platform".into()),
            uid: Some("old-uid".into()),
            resource_version: Some("42".into()),
            labels: labels("batch.kubernetes.io/controller-uid"),
            ..Default::default()
        },
        spec: Some(JobSpec {
            selector: Some(LabelSelector::default()),
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: labels("job-name"),
                    ..Default::default()
                }),
                spec: None,
            },
            ..Default::default()
        }),
        status: Some(Default::default()),
    };

    let copy = job_copy(&old);
    assert_eq!(copy.metadata.name.as_deref(), Some("migrate"));
    assert_eq!(copy.metadata.uid, None);
    assert_eq!(copy.metadata.resource_version, None);
    assert!(copy.status.is_none());
    let spec = copy.spec.unwrap();
    assert!(spec.selector.is_none());
    let pod_labels = spec.template.metadata.unwrap().labels.unwrap();
    assert_eq!(pod_labels.len(), 1);
    assert_eq!(pod_labels["app"], "migrate");
    assert_eq!(copy.metadata.labels.unwrap().len(), 1);
}
