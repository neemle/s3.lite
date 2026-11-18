use std::fmt;

/// Several errors reported as one (the result of joining the failures of parallel work). `Display` lists the
/// members one per line; every member stays reachable for [`crate::has`] and [`crate::find`].
#[derive(Debug)]
pub struct ErrorSet {
    errs: Vec<anyhow::Error>,
}

impl ErrorSet {
    /// `None` when no element holds an error, otherwise one error that carries all of them.
    pub fn join<I>(errs: I) -> Option<anyhow::Error>
    where
        I: IntoIterator<Item = Option<anyhow::Error>>,
    {
        let errs: Vec<anyhow::Error> = errs.into_iter().flatten().collect();
        if errs.is_empty() {
            None
        } else {
            Some(anyhow::Error::new(ErrorSet { errs }))
        }
    }

    pub fn members(&self) -> &[anyhow::Error] {
        &self.errs
    }
}

impl fmt::Display for ErrorSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, error) in self.errs.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ErrorSet {}
