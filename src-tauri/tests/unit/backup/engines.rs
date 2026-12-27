use super::*;

#[test]
fn a_container_is_known_by_its_variables() {
    assert_eq!(of_variables(["PATH", "PGDATA"].into_iter()), Some(Kind::Postgres));
    assert_eq!(of_variables(["VALKEY_VERSION"].into_iter()), Some(Kind::Redis));
    assert_eq!(of_variables(["PATH", "REDIS_URL", "MONGO_URL", "PGHOST"].into_iter()), None);
}

#[test]
fn a_file_belongs_to_one_engine() {
    for a in ALL {
        for b in ALL {
            let file = format!(".{}", a.engine().extension);
            assert_eq!(file.ends_with(&format!(".{}", b.engine().extension)), a == b);
        }
    }
}
