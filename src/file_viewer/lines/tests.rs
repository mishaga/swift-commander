use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use super::*;
use crate::file_viewer::tests::DataByteSource;

fn lines(content: impl Into<Vec<u8>>) -> Lines {
    Lines::new(Box::new(DataByteSource(content.into())))
}

/// A file whose content may change while it is viewed.
struct SharedSource(Rc<RefCell<Vec<u8>>>);

impl ByteSource for SharedSource {
    fn size(&self) -> u64 {
        self.0.borrow().len() as u64
    }

    fn read(&mut self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        DataByteSource(self.0.borrow().clone()).read(offset, count)
    }
}

#[test]
fn lines_are_the_same_in_any_order() {
    let content: Vec<String> = (0..60_000)
        .map(|i| format!("{i}{}", "ж".repeat(i % 50)))
        .collect();
    let mut all = lines(content.join("\r\n"));
    // Scanned bit by bit, so that the last block is decoded before it is complete.
    for (i, text) in content.iter().enumerate() {
        all.scan(i);
        let line = all.get(i).unwrap();
        assert_eq!((&line.text, line.number), (text, i + 1));
    }
    all.scan(usize::MAX);
    assert_eq!((all.count(), all.numbered()), (60_000, 60_000));
    assert!(all.get(60_000).is_none());
    for i in (0..content.len()).rev().chain([30_000, 0, 59_999]) {
        assert_eq!(all.get(i).unwrap().text, content[i]);
    }
}

#[test]
fn pieces_are_the_same_when_read_again() {
    let long = "x".repeat(MAX_LINE * 9 + 5);
    let mut all = lines(format!("a\n{long}\n{long}\r\nb\n"));
    all.scan(usize::MAX);
    assert!(all.blocks.len() > 2);
    let mut text = String::new();
    for i in 0..all.count() {
        let line = all.get(i).unwrap();
        if i > 0 && !line.continues {
            text.push('\n');
        }
        text.push_str(&line.text);
        assert_eq!(line.number, text.matches('\n').count() + 1);
    }
    assert!(text == format!("a\n{long}\n{long}\nb\n"));
}

#[test]
fn memory_does_not_grow_with_the_file() {
    // Ordinary lines, empty ones, and no line breaks at all.
    for (line, count) in [
        ("0123456789".repeat(8) + "\n", 300_000),
        ("\n".into(), 2_000_000),
    ]
    .into_iter()
    .chain([("x".to_string(), 20_000_000)])
    {
        let size = line.len() * count;
        let mut all = lines(line.repeat(count));
        all.scan(usize::MAX);
        assert!(all.kept.is_empty());
        assert!(all.blocks.len() <= size / BLOCK_LINES + 1);
        for i in (0..all.count()).step_by(3) {
            all.get(i);
        }
        assert_eq!(all.kept.len(), KEPT_BLOCKS);
        let largest = all.kept.iter().map(|(_, lines)| lines.len()).max();
        assert!(largest <= Some(BLOCK_LINES));
    }
}

#[test]
fn lines_that_are_gone_are_empty() {
    let content = Rc::new(RefCell::new("line\n".repeat(50_000).into_bytes()));
    let mut all = Lines::new(Box::new(SharedSource(content.clone())));
    all.scan(usize::MAX);
    content.borrow_mut().truncate(12);
    assert_eq!(all.get(1).unwrap().text, "line");
    assert!(all.problem.take().is_some());
    assert_eq!(all.get(2).unwrap().text, "li");
    assert_eq!(all.get(3).unwrap().text, "");
    assert_eq!(all.problem, None); // told once for a block
    let last = all.get(50_000).unwrap();
    assert_eq!((last.text.as_str(), last.number), ("", 50_001));
}

#[test]
fn changed_content_keeps_the_number_of_lines() {
    let content = Rc::new(RefCell::new(b"one\ntwo".to_vec()));
    let mut all = Lines::new(Box::new(SharedSource(content.clone())));
    all.scan(usize::MAX);
    *content.borrow_mut() = b"\n\n\n\n\n\n\n".to_vec();
    assert_eq!(all.get(1).unwrap().text, "");
    assert_eq!(all.count(), 2);
}
