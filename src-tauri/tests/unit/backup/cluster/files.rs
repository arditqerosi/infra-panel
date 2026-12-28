use super::*;

#[test]
fn finds_the_filer_and_its_port() {
    let port = |line: &str| filer_port(&line.split(' ').collect::<Vec<_>>());
    assert_eq!(port("weed server -dir=/data -filer -s3 -s3.port=9000"), Some(8888));
    assert_eq!(port("/usr/bin/weed -v=1 server --filer=true -filer.port 9999"), Some(9999));
    assert_eq!(port("weed server -s3"), Some(8888));
    assert_eq!(port("weed filer -port=8000 -master=m:9333"), Some(8000));
    for none in ["weed server -dir=/data", "weed server -filer=false", "weed volume -port=8080", "weed shell", "weed"] {
        assert_eq!(port(none), None, "{none}");
    }
}

#[test]
fn reads_the_keys_of_the_right_process() {
    let output = "#program\nweed\nshell\n#settings\n[jwt.filer_signing]\nkey = \"wrong\"\n\n#program\nweed\nserver\n-filer\n#settings\n[jwt.signing]\nkey = \"volume\"\n[jwt.filer_signing]\nkey = \"w=1\" # note\nexpires_after_seconds = 10\n[jwt.filer_signing.read]\nkey = 'r'\n\n#variables\n";
    assert_eq!(parse_setup(output), Some(Filer { port: 8888, write_key: Some("w=1".into()), read_key: Some("r".into()) }));
    assert_eq!(parse_setup("#program\nweed\nfiler\n#variables\nWEED_JWT_FILER_SIGNING_KEY=env\n"), Some(Filer { port: 8888, write_key: Some("env".into()), read_key: None }));
    assert_eq!(parse_setup("#program\nweed\nvolume\n#variables\n"), None);
    assert_eq!(key_of("[jwt.filer_signing]\nkey = \"\"", "jwt.filer_signing"), None);
}

#[test]
fn a_pass_is_a_signed_token() {
    // Checked with another implementation: HMAC-SHA256 over the two first parts.
    let token = pass("secret", 0).unwrap();
    assert!(token.starts_with("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJleHAiOjYwMH0."), "{token}");
    assert_ne!(token, pass("other", 0).unwrap());
}

#[test]
fn only_files_that_soon_delete_themselves_are_left_out() {
    for ttl in ["1d", "7d", "1w", "30m", "12h"] {
        assert!(short_lived(ttl), "{ttl}");
    }
    for ttl in ["", "8d", "2w", "1M", "1y", "0d", "d", "200h"] {
        assert!(!short_lived(ttl), "{ttl}");
    }
}

fn archive(files: &[(&str, &[u8])]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("files-{}", uuid::Uuid::new_v4()));
    let mut archive: Archive = tar::Builder::new(GzEncoder::new(std::fs::File::create(&path).unwrap(), Compression::fast()));
    let entry = Entry { full_path: String::new(), mode: 0, mtime: None, mime: "image/webp".into(), extended: Some([("cache-control".into(), "bWF4LWFnZT02MA==".into()), ("Seaweed-X".into(), "eA==".into())].into()) };
    for (name, content) in files {
        begin(&mut archive, name, content.len() as u64, &entry).unwrap();
        archive.get_mut().write_all(content).unwrap();
        archive.get_mut().write_all(&vec![0; (512 - content.len() % 512) % 512]).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap();
    path
}

#[tokio::test]
async fn an_archive_gives_back_names_types_and_content() {
    let long = format!("a/{}/ë & \"q\"", "n".repeat(300));
    let big = vec![7; 100_000];
    let path = archive(&[(&long, b"x"), ("empty", b""), ("exact", &[1; 512]), ("big", &big)]);
    let mut seen = Vec::new();
    read_all(&path, |stored, content| {
        let mut data = Vec::new();
        content.read_to_end(&mut data)?;
        assert_eq!(stored.size, data.len() as u64);
        assert_eq!(stored.headers, [("Content-Type".to_string(), "image/webp".to_string()), ("Cache-Control".into(), "max-age=60".into())]);
        seen.push((stored.name, data));
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, [(long, b"x".to_vec()), ("empty".into(), vec![]), ("exact".into(), vec![1; 512]), ("big".into(), big)]);

    check(path.clone()).await.unwrap();
    let whole = std::fs::read(&path).unwrap();
    for length in [0, whole.len() / 2, whole.len() - 1] {
        std::fs::write(&path, &whole[..length]).unwrap();
        assert!(check(path.clone()).await.is_err(), "{length} of {}", whole.len());
    }
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn a_name_that_leaves_the_bucket_is_refused() {
    for name in ["../private/x", "a/../../x", "/x", "a//b"] {
        let path = archive(&[(name, b"x")]);
        assert!(check(path.clone()).await.is_err(), "{name}");
        std::fs::remove_file(path).unwrap();
    }
}
