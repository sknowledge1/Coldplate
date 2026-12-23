use std::io::{self, BufRead, Write};

use super::Talk;
use crate::folder::{Known, Publish, known, needed};
use crate::record::Recording;
use crate::send::{self, Problem};

impl<I: BufRead, O: Write> Talk<I, O> {
    pub(super) fn same(
        &mut self,
        copies: &[Recording],
        options: &mut Publish,
        demo: bool,
    ) -> io::Result<()> {
        for copy in copies {
            let mut all = known(copies, options).into_iter();
            let Some(asked) = all.find(|one| one.place == copy.place && !one.folders.is_empty())
            else {
                continue;
            };
            self.say("")?;
            self.say(&asked.device)?;
            self.say(&format!("  {} {}", Known::text(), Known::help()))?;
            let choices = asked.choices();
            loop {
                self.choices(&choices, "\n  ")?;
                let chosen = self.choose("  >", choices.len())?;
                let Some(folder) = asked.folder(chosen) else {
                    break;
                };
                let paths = needed(copy, folder, &options.existing);
                let files = send::contents(paths, demo).recv();
                match files.unwrap_or(Err(Problem::Stopped)) {
                    Ok(files) => {
                        options.published.extend(files);
                        options.same_unit.insert(copy.place, folder.clone());
                        break;
                    }
                    Err(problem) => self.say(&problem.text())?,
                }
            }
        }
        Ok(())
    }
}
