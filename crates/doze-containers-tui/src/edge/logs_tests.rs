use super::*;

#[test]
fn saving_a_log_again_leaves_the_first_one_alone() {
    let dir = std::env::temp_dir().join(format!("dzc-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("web.log").display().to_string();
    save(&file, &["first".to_owned()]);
    save(&file, &["second".to_owned()]);
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(
        (read("web.log"), read("web-2.log")),
        ("first\n".into(), "second\n".into())
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
