//! The visibility of the fields of a type.
//!
//! A field may say who sees it: `pub name :str` is seen from every module,
//! `priv name :str` only from the one that declares the type. A field that
//! says nothing is private, the same way a declaration that says nothing is.

use super::TypeChecker;
use crate::error::{Result, type_error_at_span};
use crate::parser::ast::Visibility;

impl TypeChecker {
    /// Checks that the field may be read from here.
    ///
    /// A public field is seen from everywhere. A private one is seen from the
    /// file that declares the type, and from nowhere else.
    pub(super) fn check_field_visibility(
        &self,
        type_name: &str,
        field_name: &str,
        visibility: Visibility,
        origin: Option<&str>,
    ) -> Result<()> {
        if visibility == Visibility::Public {
            return Ok(());
        }
        // The program is a single file: every field is seen from it.
        let (Some(origin), Some(current)) = (origin, self.current_filename.as_deref()) else {
            return Ok(());
        };
        if origin == current {
            return Ok(());
        }
        Err(type_error_at_span(
            self.current_span,
            format!(
                "Field '{}' of '{}' is private: it is only visible in the module that declares it",
                field_name, type_name
            ),
        ))
    }
}
