use crate::app::{Conversation, Reply};
use crate::editor::Editor;
use std::io::{self, Write as _};
use std::path::Path;

/// Plain terminal conversation for commands run from the shell.
/// Questions go to stderr so stdout carries only command output.
pub struct Console {
    editor: Editor,
}

impl Console {
    pub fn new(editor: Editor) -> Console {
        Console { editor }
    }
}

impl Conversation for Console {
    fn ask(&mut self, _: &str, question: &str) -> io::Result<Reply> {
        let mut stderr = io::stderr();
        write!(stderr, "{question}\n> ")?;
        stderr.flush()?;
        let mut line = String::new();
        match io::stdin().read_line(&mut line)? {
            0 => Ok(Reply::Abort),
            _ => Ok(Reply::Answer(line.trim_end_matches(['\n', '\r']).into())),
        }
    }

    fn edit(&mut self, path: &Path) -> io::Result<()> {
        self.editor.open(path)
    }
}
