//! `Run`, `Nest` and `MacroFilePlay` play another macro and go on behind it; `Chain` plays one when this macro has
//! ended. Live WP 8.1 gives the other macro variables of its own (docs/re/10-macros-and-preferences.md).

use crate::macro_engine::{decode_wcm_source, parse_macro, Interpreter, MacroError, MacroHost};
use std::path::{Path, PathBuf};

/// Macros that play one another go no deeper.
const MOST_NESTED: usize = 4;

impl Interpreter {
    /// The file of the macro `name`: as it is given, or in the folder for macros, with or without its extension.
    fn macro_file(&self, name: &str, host: &dyn MacroHost) -> Option<PathBuf> {
        let given = self.in_folder(name.trim());
        let files = &host.preferences().files;
        let folders = [&files.macros_dir, &files.supplemental_macros_dir].map(|d| Path::new(d).join(name.trim()));
        let places = [PathBuf::from(given)].into_iter().chain(folders);
        places.flat_map(|p| [p.clone(), PathBuf::from(format!("{}.wcm", p.display()))]).find(|p| p.is_file())
    }

    pub(crate) fn play_other(&mut self, command: &str, name: &str, host: &mut dyn MacroHost) -> Result<(), MacroError> {
        let fail = |e: String| MacroError::RuntimeError(format!("{command}: {name}: {e}"));
        if self.nested >= MOST_NESTED {
            return Err(fail("too many macros play one another".into()));
        }
        let file = self.macro_file(name, host).ok_or_else(|| fail("there is no such macro".into()))?;
        let source = decode_wcm_source(&std::fs::read(&file).map_err(|e| fail(e.to_string()))?)?;
        let program = parse_macro(&source)?;
        let mut other = Interpreter::new(&program, self.max_steps.saturating_sub(self.steps).max(1));
        other.nested = self.nested + 1;
        // The stack is one for all of them.
        other.call_depth = self.call_depth + crate::macro_engine::MAX_MACRO_CALL_DEPTH / 5;
        other.folder = self.folder.clone();
        other.inside_part = self.inside_part || !self.parts.is_empty();
        let done = other.run_root(&program.statements, host).and_then(|_| other.play_chained(host));
        self.steps = self.steps.saturating_add(other.steps + 1);
        self.commands_executed += other.commands_executed;
        self.messages.append(&mut other.messages);
        for name in other.unknown_commands {
            if !self.unknown_commands.contains(&name) {
                self.unknown_commands.push(name);
            }
        }
        done
    }

    /// What `Chain` has left for the end of the macro.
    pub(crate) fn play_chained(&mut self, host: &mut dyn MacroHost) -> Result<(), MacroError> {
        match self.chained.take() {
            Some(name) => self.play_other("Chain", &name, host),
            None => Ok(()),
        }
    }
}
