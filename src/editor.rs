use std::io;
use std::path::Path;
use std::process::Command;

pub struct Editor {
    command: String,
}

impl Editor {
    pub fn new(command: String) -> Editor {
        Editor { command }
    }

    pub fn open(&self, path: &Path) -> io::Result<()> {
        let mut words = self.command.split_whitespace();
        let program = words.next().unwrap_or("vi");
        Command::new(program)
            .args(words)
            .arg(path)
            .status()
            .map(drop)
    }
}
