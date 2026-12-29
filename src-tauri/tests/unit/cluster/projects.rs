use super::*;

async fn pool_with_cluster() -> DbPool {
    let pool = crate::live_tests::pool().await;
    let cluster = Cluster { id: "all".into(), name: "servers".into(), context: Some("one".into()), monitored: true, ..crate::live_tests::cluster() };
    repository::save(&pool, &cluster).await.unwrap();
    pool
}

fn project(id: &str, namespaces: &str, owner: &Cluster) -> Cluster {
    Cluster { id: id.into(), name: id.into(), namespaces: Some(namespaces.into()), repo_path: Some(format!("~/{id}")), ..owner.clone() }.reached_like(owner)
}

#[tokio::test]
async fn a_project_is_reached_like_its_cluster_also_after_a_change() {
    let pool = pool_with_cluster().await;
    let mut owner = repository::find(&pool, "all").await.unwrap();
    repository::save(&pool, &project("shop", "shop", &owner)).await.unwrap();

    owner.context = Some("two".into());
    owner.read_only = true;
    repository::save(&pool, &owner).await.unwrap();

    let shop = repository::find(&pool, "shop").await.unwrap();
    assert_eq!((shop.context.as_deref(), shop.connection_id()), (Some("two"), "all"));
    assert!(shop.read_only, "it may not do more than its cluster");
    assert!(repository::list(&pool).await.unwrap().iter().all(|c| c.read_only));
    assert!(repository::projects_of(&pool, "all").await.unwrap()[0].read_only);
    owner.read_only = false;
    repository::save(&pool, &owner).await.unwrap();
    assert!(!repository::find(&pool, "shop").await.unwrap().read_only, "nobody chose that for the project");
    assert!(!shop.monitored, "its cluster is watched already");
    assert_eq!((shop.repo_path.as_deref(), shop.namespaces.as_deref()), (Some("~/shop"), Some("shop")), "its own stay");
}

#[tokio::test]
async fn projects_go_with_their_cluster() {
    let pool = pool_with_cluster().await;
    let owner = repository::find(&pool, "all").await.unwrap();
    repository::save(&pool, &project("shop", "shop", &owner)).await.unwrap();
    sqlx::query("DELETE FROM clusters WHERE id = 'all'").execute(&pool).await.unwrap();
    assert!(repository::list(&pool).await.unwrap().is_empty());
}

#[test]
fn a_namespace_belongs_to_one_project() {
    let owner = crate::live_tests::cluster();
    let shop = project("shop", "shop, shop-jobs", &owner);
    assert!(free_namespaces(&project("taxi", "taxi", &owner), std::slice::from_ref(&shop)).is_ok());
    assert!(free_namespaces(&shop, std::slice::from_ref(&shop)).is_ok(), "saved again");
    assert!(free_namespaces(&project("taxi", "taxi,shop-jobs", &owner), std::slice::from_ref(&shop)).unwrap_err().contains("shop-jobs belongs to the project shop"));
    assert!(free_namespaces(&Cluster { namespaces: None, ..shop }, &[]).is_err(), "all of them is not a project");
}

#[tokio::test]
async fn a_deploy_of_a_project_overlaps_with_its_cluster_only() {
    let pool = pool_with_cluster().await;
    let owner = repository::find(&pool, "all").await.unwrap();
    for name in ["shop", "blog"] {
        repository::save(&pool, &project(name, name, &owner)).await.unwrap();
    }
    let ids = |all: Vec<Cluster>| all.into_iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(ids(repository::overlapping(&pool, &owner).await.unwrap()), ["all", "blog", "shop"]);
    let shop = repository::find(&pool, "shop").await.unwrap();
    assert_eq!(ids(repository::overlapping(&pool, &shop).await.unwrap()), ["shop", "all"]);
}
