use crate::editor::Editor;
use crate::session::{Conversation, UserReply};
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
    fn ask(&mut self, _: &str, question: &str) -> io::Result<UserReply> {
        let mut stderr = io::stderr();
        write!(stderr, "{question}\n> ")?;
        stderr.flush()?;
        let mut line = String::new();
        match io::stdin().read_line(&mut line)? {
            0 => Ok(UserReply::Abort),
            _ => Ok(UserReply::Answer(
                line.trim_end_matches(['\n', '\r']).into(),
            )),
        }
    }

    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &[String],
    ) -> io::Result<UserReply> {
        let mut stderr = io::stderr();
        writeln!(stderr, "{prompt}")?;
        for (index, option) in options.iter().enumerate() {
            writeln!(stderr, "{:>3}  {option}", index + 1)?;
        }
        let range = format!("pick 1-{}", options.len());
        loop {
            let UserReply::Answer(text) = self.ask(title, &range)? else {
                return Ok(UserReply::Abort);
            };
            let picked = text
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|number| options.get(number.checked_sub(1)?));
            if let Some(option) = picked {
                return Ok(UserReply::Answer(option.clone()));
            }
        }
    }

    fn edit(&mut self, path: &Path) -> io::Result<()> {
        self.editor.open(path)
    }
}
