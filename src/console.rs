//! Console-only requests return before preferences, a single-instance signal,
//! the GUI, device discovery or a helper process can be started.
use crate::i18n::Language;
use std::ffi::OsString;
use std::io::Write;

const EN: &str = "\
Usage: ak-configurator [--minimized] [--device FILTER] [--quiet]
       ak-configurator OPTION

  -h, --help                 Show usage in the system language (--help=en or --help=ru)
  -V, --version              Print the application version
  --demo-ak820               Open an isolated example without a keyboard
  --key-tester[=en|ru]       Test keys in a separate focused window
  --self-check               Check the packaged files without a keyboard
  --minimized                Start minimized
  --device FILTER            Select a keyboard when starting the editor
  -q, --quiet                Print only warnings and errors in the terminal

Discovery logs the first count and changes. Enabling diagnostics records the
next count in the local log. Quiet mode does not turn off that log.
";

const RU: &str = "\
Запуск: ak-configurator [--minimized] [--device ФИЛЬТР] [--quiet]
        ak-configurator ПАРАМЕТР

  -h, --help                 Справка на языке системы (--help=ru или --help=en)
  -V, --version              Показать версию приложения
  --demo-ak820               Открыть изолированный пример без клавиатуры
  --key-tester[=en|ru]       Проверить клавиши в отдельном активном окне
  --self-check               Проверить файлы пакета без клавиатуры
  --minimized                Запустить свёрнутым
  --device ФИЛЬТР            Выбрать клавиатуру при запуске редактора
  -q, --quiet                Выводить в терминал только предупреждения и ошибки

Число устройств выводится при первом поиске и при изменениях. После включения
диагностики следующий результат попадает в локальный журнал. Параметр --quiet
не отключает запись в этот журнал.
";

fn help(language: Language) -> String {
    let mut output = format!("AK Configurator {}\n\n", env!("CARGO_PKG_VERSION"));
    output.push_str(if language == Language::Russian {
        RU
    } else {
        EN
    });
    #[cfg(feature = "mcp")]
    output.push_str(if language == Language::Russian {
        "\n  --mcp-stdio                Запустить локальный MCP в режиме чтения\n"
    } else {
        "\n  --mcp-stdio                Start the local MCP server in read-only mode\n"
    });
    output
}

fn console_request(args: &[OsString]) -> Result<Option<String>, &'static str> {
    let mut flags = args.iter().filter_map(|s| s.to_str()).filter(|s| {
        matches!(*s, "-h" | "--help" | "-V" | "--version")
            || s.starts_with("--help=")
            || s.starts_with("--version=")
    });
    let Some(flag) = flags.next() else {
        return Ok(None);
    };
    if args.len() != 1 {
        return Err("Use --help or --version on its own");
    }
    Ok(Some(match flag {
        "-V" | "--version" => format!("AK Configurator {}\n", env!("CARGO_PKG_VERSION")),
        "-h" | "--help" => help(crate::i18n::default_language()),
        "--help=ru" => help(Language::Russian),
        "--help=en" => help(Language::English),
        _ => return Err("Use --help, --help=en, --help=ru or --version"),
    }))
}

pub(crate) fn run_if_requested(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let args: Vec<_> = args.into_iter().skip(1).collect();
    let result = match console_request(&args) {
        Ok(text) => Ok(text?),
        Err(error) => Err(error),
    };
    #[cfg(target_os = "windows")]
    attach_parent_console();
    Some(match result {
        Ok(text) => match std::io::stdout().lock().write_all(text.as_bytes()) {
            Ok(()) => 0,
            Err(_) => 1,
        },
        Err(message) => {
            let _ = writeln!(std::io::stderr().lock(), "{message}");
            crate::runtime_safety::EXIT_USAGE
        }
    })
}

#[cfg(target_os = "windows")]
fn attach_parent_console() {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE},
    };
    // A GUI-subsystem executable may have no console. Leave redirected output
    // intact and never allocate a new window for a command-line query.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(args: &[&str]) -> Result<Option<String>, &'static str> {
        console_request(&args.iter().copied().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn help_and_version_are_standalone_and_match_the_build() {
        for flag in ["--help", "-h", "--help=en", "--help=ru"] {
            let usage = request(&[flag]).unwrap().unwrap();
            assert!(usage.contains(env!("CARGO_PKG_VERSION")));
            assert!(usage.contains("--quiet"));
            assert!(usage.contains("--demo-ak820"));
            assert!(!usage.contains("--export-layout"));
            assert_eq!(usage.contains("--mcp-stdio"), cfg!(feature = "mcp"));
        }
        assert!(request(&["--help=en"])
            .unwrap()
            .unwrap()
            .contains("Discovery"));
        assert!(request(&["--help=ru"])
            .unwrap()
            .unwrap()
            .contains("Число устройств"));
        assert_eq!(request(&["-V"]), request(&["--version"]));
        assert!(request(&["-V"])
            .unwrap()
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn console_queries_never_dispatch_to_other_modes() {
        for args in [
            &["-h", "--device=test"][..],
            &["--demo-ak820", "--help"],
            &["--version", "--mcp-stdio"],
            &["--help", "--ak820-helper"],
            &["--self-check", "-V"],
            &["--help=xx"],
            &["--version=1"],
        ] {
            assert!(request(args).is_err());
        }
        for args in [
            &[][..],
            &["--device=help"],
            &["--minimized", "-q"],
            &["--mcp-stdio"],
        ] {
            assert_eq!(request(args), Ok(None));
        }
    }
}
