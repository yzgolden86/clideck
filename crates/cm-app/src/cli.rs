use std::{ffi::OsString, path::PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LaunchOptions {
    pub(crate) smoke_test_ms: Option<u32>,
    pub(crate) data_dir: Option<PathBuf>,
}

impl LaunchOptions {
    pub(crate) fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut arguments = arguments.into_iter();
        let mut options = Self::default();

        while let Some(argument) = arguments.next() {
            if argument == "--data-dir" {
                if options.data_dir.is_some() {
                    return Err("--data-dir may only be specified once".into());
                }
                let value = arguments.next().ok_or("--data-dir requires a directory")?;
                if value.is_empty() || value.to_string_lossy().starts_with("--") {
                    return Err("--data-dir requires a nonempty directory".into());
                }
                options.data_dir = Some(value.into());
                continue;
            }
            if argument != "--smoke-test-ms" {
                return Err(format!(
                    "unrecognized argument: {}",
                    argument.to_string_lossy()
                ));
            }
            if options.smoke_test_ms.is_some() {
                return Err("--smoke-test-ms may only be specified once".into());
            }

            let value = arguments
                .next()
                .ok_or("--smoke-test-ms requires a millisecond value")?;
            let milliseconds = value
                .to_str()
                .and_then(|value| value.parse::<u32>().ok())
                .ok_or("--smoke-test-ms must be an integer between 0 and 4294967295")?;
            options.smoke_test_ms = Some(milliseconds);
        }

        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::LaunchOptions;
    use std::ffi::OsString;

    #[test]
    fn normal_launch_has_no_exit_timer() {
        let options = LaunchOptions::parse([]).unwrap();
        assert_eq!(options.smoke_test_ms, None);
    }

    #[test]
    fn smoke_test_uses_the_requested_milliseconds() {
        let options =
            LaunchOptions::parse(["--smoke-test-ms", "1200"].map(OsString::from)).unwrap();
        assert_eq!(options.smoke_test_ms, Some(1200));
    }

    #[test]
    fn zero_milliseconds_still_selects_smoke_test_mode() {
        let options = LaunchOptions::parse(["--smoke-test-ms", "0"].map(OsString::from)).unwrap();
        assert_eq!(options.smoke_test_ms, Some(0));
    }

    #[test]
    fn invalid_arguments_cannot_silently_launch_a_persistent_window() {
        let invalid_arguments: &[&[&str]] = &[
            &["--unknown"],
            &["--data-dir"],
            &["--data-dir", ""],
            &["--data-dir", "--smoke-test-ms", "1"],
            &["--data-dir", "a", "--data-dir", "b"],
            &["--smoke-test-ms"],
            &["--smoke-test-ms", ""],
            &["--smoke-test-ms", "-1"],
            &["--smoke-test-ms", "abc"],
            &["--smoke-test-ms", "1.5"],
            &["--smoke-test-ms", "4294967296"],
            &["--smoke-test-ms", "18446744073709551615"],
            &["--smoke-test-ms", "1200", "unexpected"],
            &["--smoke-test-ms", "1200", "--smoke-test-ms", "1500"],
        ];

        for arguments in invalid_arguments {
            assert!(
                LaunchOptions::parse(arguments.iter().map(OsString::from)).is_err(),
                "accepted invalid arguments: {arguments:?}"
            );
        }
    }

    #[test]
    fn portable_data_directory_accepts_spaces_unicode_and_both_option_orders() {
        for arguments in [
            ["--data-dir", "C:/项目 folder", "--smoke-test-ms", "1200"],
            ["--smoke-test-ms", "1200", "--data-dir", "C:/项目 folder"],
        ] {
            let options = LaunchOptions::parse(arguments.map(OsString::from)).unwrap();
            assert_eq!(options.data_dir, Some("C:/项目 folder".into()));
            assert_eq!(options.smoke_test_ms, Some(1200));
        }
    }
}
