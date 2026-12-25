//! Chats in the shapes SillyTavern and Marinara Engine export. Every line was written for these tests.

use serde_json::{json, Value as Json};
use sylvia_app::chat_file::{is_chat, read_chat, Message, ReadChat, Voice, MAX_MESSAGES};

fn file(lines: &[Json]) -> Vec<u8> {
    lines.iter().map(Json::to_string).collect::<Vec<_>>().join("\n").into_bytes()
}

fn read(lines: &[Json]) -> ReadChat {
    read_chat(&file(lines)).unwrap().expect("a chat")
}

fn sillytavern_header() -> Json {
    json!({"chat_metadata": {"note_prompt": "", "tainted": true}, "user_name": "unused", "character_name": "unused"})
}

fn line(name: &str, player: bool, text: &str) -> Json {
    json!({"name": name, "is_user": player, "is_system": false, "send_date": "2026-12-22T12:06:43.862Z",
        "mes": text, "extra": {}})
}

fn marinara_line(role: &str, name: &str, text: &str) -> Json {
    json!({"name": name, "is_user": role == "user", "is_system": role == "system", "role": role, "mes": text,
        "swipes": [text], "swipe_id": 0, "extra": {"marinara_role": role, "isGenerated": role != "user"}})
}

fn said(message: &Message) -> (Voice, &str, &str, bool) {
    (message.voice, message.name.as_str(), message.text.as_str(), message.hidden)
}

#[test]
fn a_sillytavern_chat_keeps_the_chosen_replies_and_marks_what_was_hidden() {
    let mut chosen = line("Tamsin Rook", false, "Tide waits for nobody, {{user}}.");
    chosen["swipes"] = json!(["You again?", "Tide waits for nobody, {{user}}.", "Mind the plank."]);
    chosen["swipe_id"] = 1.into();
    let mut hidden = line("Wren", true, "Never mind that.");
    hidden["is_system"] = true.into();
    let mut narrator = line("System", false, "The lanterns go out.");
    narrator["extra"] = json!({"type": "narrator"});
    let mut comment = line("Note", false, "Ask about the ferry later.");
    comment["is_system"] = true.into();
    comment["extra"] = json!({"type": "comment"});
    let mut picture = line("Tamsin Rook", false, "Look.");
    picture["extra"] = json!({"media": [{"url": "user/images/a.png"}, {"url": "user/images/b.png"}]});
    let read = read(&[sillytavern_header(), chosen, hidden, narrator, comment, picture]);
    let messages: Vec<_> = read.chat.messages.iter().map(said).collect();
    assert_eq!(
        messages,
        [
            (Voice::Character, "Tamsin Rook", "Tide waits for nobody, Wren.", false),
            (Voice::Player, "Wren", "Never mind that.", true),
            (Voice::Narrator, "System", "The lanterns go out.", false),
            (Voice::Note, "Note", "Ask about the ferry later.", false),
            (Voice::Character, "Tamsin Rook", "Look.", false),
        ]
    );
    let story: Vec<bool> = read.chat.messages.iter().map(Message::is_story).collect();
    assert_eq!(story, [true, false, true, false, true]);
    assert_eq!(
        (read.chat.player.as_str(), read.chat.characters.as_slice()),
        ("Wren", &["Tamsin Rook".into()][..])
    );
    assert_eq!((read.other_versions, read.attachments, read.key_removed), (2, 2, false));
    assert_eq!(read.damaged_lines, [0; 0]);
}

#[test]
fn a_marinara_chat_names_its_player_from_the_first_line() {
    let header = json!({"user_name": "Wren", "character_name": "Corin Ashwell", "chat_metadata": {"mode": "roleplay"}});
    let mut hidden = marinara_line("assistant", "Corin Ashwell", "Forget the seal.");
    hidden["extra"]["hiddenFromAI"] = true.into();
    let read = read(&[
        header,
        marinara_line("assistant", "Corin Ashwell", "You are late, {{user}}."),
        marinara_line("user", "User", "The road flooded, {{char}}."),
        marinara_line("narrator", "Narrator", "The bell rings."),
        marinara_line("system", "System", "The scene was changed."),
        hidden,
    ]);
    let messages: Vec<_> = read.chat.messages.iter().map(said).collect();
    assert_eq!(
        messages,
        [
            (Voice::Character, "Corin Ashwell", "You are late, Wren.", false),
            (Voice::Player, "Wren", "The road flooded, Corin Ashwell.", false),
            (Voice::Narrator, "Narrator", "The bell rings.", false),
            (Voice::Note, "System", "The scene was changed.", false),
            (Voice::Character, "Corin Ashwell", "Forget the seal.", true),
        ]
    );
}

#[test]
fn a_group_keeps_each_speaker() {
    let read = read(&[
        sillytavern_header(),
        line("Tamsin Rook", false, "I am {{char}}."),
        line("Old Bram", false, "And I am {{char}}."),
        line("Tamsin Rook", false, "Row."),
    ]);
    assert_eq!(read.chat.characters, ["Tamsin Rook", "Old Bram"]);
    assert_eq!(read.chat.messages[1].text, "And I am Old Bram.");
}

#[test]
fn a_damaged_line_is_named_and_the_rest_is_read() {
    let mut source = file(&[sillytavern_header(), line("Wren", true, "One.")]);
    source.extend(b"\r\n{\"name\": \"Wren\", \"mes\": \"cut o\n\n");
    source.extend(file(&[
        json!({"name": "Wren", "is_user": true}),
        line("Wren", true, "Two."),
        line("Wren", true, "  "),
    ]));
    let read = read_chat(&source).unwrap().unwrap();
    let texts: Vec<&str> = read.chat.messages.iter().map(|message| message.text.as_str()).collect();
    assert_eq!(texts, ["One.", "Two."]);
    assert_eq!(read.damaged_lines, [3, 5]);
}

#[test]
fn no_key_comes_in_with_a_chat() {
    let key = format!("sk-{}", "a1B2".repeat(8));
    let mut header = sillytavern_header();
    header["chat_metadata"]["api_key"] = key.as_str().into();
    let mut reply = line("Tamsin Rook", false, "Here.");
    reply["extra"] = json!({"reasoning": key, "model": key, "token": "plain words"});
    let read = read(&[header, reply, line("Wren", true, &format!("My key is {key}, keep it."))]);
    let kept = serde_json::to_string(&read.chat).unwrap();
    assert!(!kept.contains(&key) && !kept.contains("plain words"), "{kept}");
    assert_eq!(read.chat.messages[1].text, "My key is [key removed], keep it.");
    assert!(read.key_removed);
}

#[test]
fn a_picture_written_into_a_message_is_counted_and_left_out() {
    let read = read(&[
        sillytavern_header(),
        line("Tamsin Rook", false, "The map: ![map](data:image/png;base64,iVBORw0KGgo=) Keep it."),
        line("Tamsin Rook", false, "![map](data:image/png;base64,iVBORw0KGgo=)"),
    ]);
    assert_eq!(read.chat.messages.len(), 1);
    assert_eq!(read.chat.messages[0].text, "The map:  Keep it.");
    assert_eq!(read.attachments, 2);
}

#[test]
fn other_files_are_not_chats_and_a_chat_too_long_says_so() {
    for other in
        [json!({"entries": {}}), json!({"spec": "chara_card_v2", "data": {"name": "Wren"}}), json!([1])]
    {
        assert!(!is_chat(&file(&[other])));
    }
    assert!(!is_chat(b"") && !is_chat(b"Wren: One."));
    assert_eq!(
        read_chat(&file(&[sillytavern_header()])).unwrap_err().message(),
        "This chat has no message that can be read. Export it again from its app."
    );
    let mut long = vec![sillytavern_header()];
    long.resize(MAX_MESSAGES + 2, line("Wren", true, "On."));
    assert_eq!(
        read_chat(&file(&long)).unwrap_err().message(),
        "This chat has 20,001 messages, and Sylvia reads up to 20,000. Export a part of it from its app."
    );
}
