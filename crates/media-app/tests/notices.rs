//! The licences of what the app contains.

mod common;

use common::rig;
use media_app::api::{Command, ErrorCode, Reply};

#[tokio::test]
async fn reads_the_licences_next_to_the_app() {
    let r = rig();
    let file = r.dir.path().join("notices.json");
    std::fs::write(
        &file,
        r#"[{"name":"One","version":"1.0","licence":"MIT","address":"https://a.example","text":"Do."}]"#,
    )
    .unwrap();
    let Ok(Reply::Notices { items }) = r.app.dispatch(Command::GetNotices).await else {
        panic!()
    };
    assert_eq!(items.len(), 1);
    assert_eq!((&*items[0].name, &*items[0].text), ("One", "Do."));
}

#[tokio::test]
async fn says_where_else_they_are_when_the_file_is_missing_or_damaged() {
    let r = rig();
    for damaged in [false, true] {
        if damaged {
            std::fs::write(r.dir.path().join("notices.json"), "[{").unwrap();
        }
        let error = r.app.dispatch(Command::GetNotices).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(
            error.message,
            "The licences could not be read. They are also on the project's page."
        );
    }
}
