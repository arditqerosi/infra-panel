//! What a running PostgreSQL tells about itself.

/// Each row starts with what it is about. Fields are separated by tabs.
pub const ASK: &str = r#"q() { psql -X -At -F "$(printf '\t')" -v ON_ERROR_STOP=1 -d "$1" -c "$2" </dev/null; }
main="${POSTGRES_DB:-$PGUSER}"
q "$main" "SELECT 'server', current_setting('server_version_num'), current_user, (SELECT rolname FROM pg_roles WHERE oid = 10), (SELECT sum(pg_database_size(oid)) FROM pg_database), current_setting('shared_preload_libraries')" || exit 1
q "$main" "SELECT 'database', d.datname, pg_get_userbyid(d.datdba), pg_encoding_to_char(d.encoding), j->>'datlocprovider', d.datcollate, d.datctype, coalesce(j->>'datlocale', j->>'daticulocale', '') FROM pg_database d, to_jsonb(d) j WHERE d.datallowconn AND NOT d.datistemplate ORDER BY 2" || exit 1
q "$main" "SELECT datname FROM pg_database WHERE datallowconn AND NOT datistemplate" | while IFS= read -r name; do
  q "$name" "SELECT 'extension', extname FROM pg_extension" || echo unreadable
  q "$name" "SELECT 'tables', current_database(), count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('r', 'p') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'" || echo unreadable
done"#;

/// In the standard image of the operator, and what PostgreSQL itself brings along.
const IN_THE_IMAGE: &[&str] = &[
    "amcheck", "autoinc", "bloom", "btree_gin", "btree_gist", "citext", "cube", "dblink", "dict_int", "dict_xsyn", "earthdistance", "file_fdw", "fuzzystrmatch",
    "hstore", "insert_username", "intagg", "intarray", "isn", "lo", "ltree", "moddatetime", "pageinspect", "pg_buffercache", "pg_freespacemap", "pg_prewarm",
    "pg_stat_statements", "pg_surgery", "pg_trgm", "pg_visibility", "pg_walinspect", "pgaudit", "pgcrypto", "pgrowlocks", "pgstattuple", "plpgsql",
    "postgres_fdw", "refint", "seg", "sslinfo", "tablefunc", "tcn", "tsm_system_rows", "tsm_system_time", "unaccent", "uuid-ossp", "vector", "xml2",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Database {
    pub name: String,
    pub owner: String,
    pub encoding: String,
    /// `c`, `i` for ICU, `b` for PostgreSQL's own.
    pub provider: String,
    pub collate: String,
    pub ctype: String,
    /// Of ICU or PostgreSQL's own.
    pub locale: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    pub major: u32,
    pub user: String,
    /// The user that PostgreSQL was made with. The operator does not bring this one along.
    pub first_user: String,
    pub bytes: i64,
    pub libraries: Vec<String>,
    pub databases: Vec<Database>,
    pub extensions: Vec<String>,
    /// There are tables in the database `postgres`, which the operator does not bring along.
    pub in_postgres: bool,
}

pub fn read(text: &str) -> Result<Source, String> {
    let mut source = Source::default();
    for line in text.lines() {
        match line.split('\t').collect::<Vec<_>>().as_slice() {
            ["server", version, user, first, bytes, libraries] => {
                source.major = version.parse::<u32>().map_err(|_| "Its version cannot be read")? / 10_000;
                source.user = user.to_string();
                source.first_user = first.to_string();
                source.bytes = bytes.parse().unwrap_or_default();
                source.libraries = libraries.split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
            }
            ["database", name, owner, encoding, provider, collate, ctype, locale] => source.databases.push(Database {
                name: name.to_string(),
                owner: owner.to_string(),
                encoding: encoding.to_string(),
                provider: provider.to_string(),
                collate: collate.to_string(),
                ctype: ctype.to_string(),
                locale: locale.to_string(),
            }),
            ["extension", name] => source.extensions.push(name.to_string()),
            ["tables", "postgres", number] => source.in_postgres = *number != "0",
            ["tables", ..] => {}
            _ => return Err("Its databases could not all be read".to_string()),
        }
    }
    if source.major == 0 {
        return Err("It did not tell its version".to_string());
    }
    source.extensions.sort();
    source.extensions.dedup();
    Ok(source)
}

impl Source {
    pub fn not_in_the_image(&self) -> Vec<String> {
        // `auto_explain` and the like are libraries only, and come with PostgreSQL.
        let libraries = self.libraries.iter().filter(|l| !matches!(l.as_str(), "auto_explain" | "auth_delay" | "passwordcheck"));
        let mut missing: Vec<String> = self.extensions.iter().chain(libraries).filter(|name| !IN_THE_IMAGE.contains(&name.as_str())).cloned().collect();
        missing.sort();
        missing.dedup();
        missing
    }

    /// What comes along by itself.
    pub fn moved(&self) -> impl Iterator<Item = &Database> {
        self.databases.iter().filter(|d| d.name != "postgres")
    }
}
