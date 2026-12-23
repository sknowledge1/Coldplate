use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use coldplate_i18n::{tr, trf};

use super::{
    Page, Saved, Sending, Stage, by_hand, enter_code, find_fork, finished, remember, remove_access,
    who_and_where,
};
use crate::folder;
use crate::record::Package;

fn line(
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    question: &str,
) -> io::Result<Option<String>> {
    write!(out, "{question} ")?;
    out.flush()?;
    let mut line = String::new();
    let open = input.read_line(&mut line)? > 0;
    Ok(open.then(|| line.trim().to_owned()))
}

fn ask(input: &mut dyn BufRead, out: &mut dyn Write, question: &str) -> io::Result<bool> {
    // i18n: The word a person types to agree in a terminal
    let yes = tr("yes");
    // i18n: {0} is a question, {1} the word for yes
    let question = trf("{0} Type {1} to agree:", &[&question, &yes]);
    let answer = line(input, out, &question)?.unwrap_or_default();
    let answer = answer.to_lowercase();
    Ok(answer == yes.to_lowercase() || answer == "yes" || answer == "y")
}

pub(crate) fn save_as(
    package: &Package,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<Option<PathBuf>> {
    let here = std::env::current_dir().unwrap_or_default();
    // i18n: {0} is a folder; Enter is the key
    let question = trf("Folder (Enter for {0}):", &[&here.display()]);
    while let Some(said) = line(input, out, &question)? {
        let parent = if said.is_empty() {
            here.clone()
        } else if let Some(rest) = said.strip_prefix("~/") {
            std::env::home_dir().unwrap_or_default().join(rest)
        } else {
            said.into()
        };
        match folder::save(package, &parent) {
            Ok(folder) => {
                // i18n: {0} is the path of a folder
                let text = trf("The files are in {0}.", &[&folder.display()]);
                writeln!(out, "{text}")?;
                return Ok(Some(folder));
            }
            Err(error) => {
                let text = trf("Could not save the copy: {0}", &[&error]);
                writeln!(out, "{text}")?;
            }
        }
    }
    Ok(None)
}

pub(crate) fn terminal(
    sending: &Sending,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    open: &dyn Fn(&str) -> bool,
) -> io::Result<Option<String>> {
    let remove = remove_access();
    let mut signed_in = false;
    while let Some(stage) = sending.wait() {
        match stage {
            Stage::Code {
                code,
                address,
                minutes,
            } => {
                signed_in = true;
                let text = enter_code(&address, minutes);
                writeln!(out, "\n{text}\n\n    {code}\n")?;
                open(&address);
            }
            Stage::Check {
                account,
                destination,
                files,
                typed,
            } => {
                for (path, size) in &files {
                    writeln!(out, "  {path} · {size} B")?;
                }
                if !typed.is_empty() {
                    writeln!(out, "{}", folder::as_typed())?;
                }
                for line in &typed {
                    writeln!(out, "  {line}")?;
                }
                writeln!(out, "{}", who_and_where(&account, &destination))?;
                if !ask(input, out, &tr("Send them now?"))? {
                    writeln!(out, "{}\n{remove}", tr("Nothing was sent."))?;
                    return Ok(None);
                }
                sending.agree();
            }
            Stage::Working(doing) => writeln!(out, "{}", doing.text())?,
            Stage::Done { address, earlier } => {
                writeln!(out, "{} {address}\n{remove}", finished(earlier))?;
                return Ok(Some(address));
            }
            Stage::Failed(problem) => {
                writeln!(out, "{}", problem.text())?;
                if !problem.again() || !ask(input, out, &tr("Try again?"))? {
                    if signed_in {
                        writeln!(out, "{remove}")?;
                    }
                    return Ok(None);
                }
                sending.again();
            }
        }
        out.flush()?;
    }
    Ok(None)
}

pub(crate) fn by_hand_in_terminal(
    saved: &mut Saved,
    demo: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    open: &dyn Fn(&str) -> bool,
) -> io::Result<Option<String>> {
    let step = |page: &Page, input: &mut dyn BufRead, out: &mut dyn Write| {
        writeln!(out, "\n{}\n{}", page.text, page.address)?;
        open(&page.address);
        line(input, out, &tr("Press Enter when you are done.")).map(|_| ())
    };
    match by_hand(&saved.package) {
        Ok(pages) => {
            for page in &pages {
                step(page, input, out)?;
            }
        }
        Err(problem) => {
            writeln!(out, "{}", problem.text())?;
            return Ok(None);
        }
    }
    let fork = loop {
        let name = line(input, out, &tr("Your GitHub user name:"))?;
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        match find_fork(&name, saved, demo) {
            Ok(fork) => break fork,
            Err(problem) => {
                writeln!(out, "{}", problem.text())?;
                if !problem.again() {
                    return Ok(None);
                }
            }
        }
    };
    let text = tr("Choose where to put the files, such as your desktop.");
    writeln!(out, "\n{text}")?;
    if save_as(&saved.package, input, out)?.is_none() {
        return Ok(None);
    }
    for page in &fork.pages(&saved.package) {
        step(page, input, out)?;
    }
    loop {
        match fork.sent(&saved.package, demo) {
            Ok(Some(address)) => {
                let _ = remember(&saved.folder, &address);
                writeln!(out, "{} {address}", finished(false))?;
                return Ok(Some(address));
            }
            Ok(None) => writeln!(out, "{}", tr("We found no pull request yet."))?,
            Err(problem) => writeln!(out, "{}", problem.text())?,
        }
        if !ask(input, out, &tr("Look again?"))? {
            return Ok(None);
        }
    }
}
