#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Error {
    DlOpenError(String),
    DlSymError(String),
}

impl Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DlOpenError(msg) => write!(f, "Shared library open error:\n{msg}"),
            Self::DlSymError(msg) => write!(f, "Shared library symlink error:\n{msg}"),
        }
    }
}

pub mod linux {
    use super::Error;
    use libc::{dlclose, dlopen, dlsym, RTLD_LAZY, RTLD_LOCAL};
    use std::{
        ffi::{c_void, CString},
        ptr::NonNull,
    };

    pub struct Module(NonNull<c_void>);

    impl Module {
        pub fn load(path: &str) -> Result<Self, Error> {
            let cpath = CString::new(path).unwrap();
            let module = unsafe { dlopen(cpath.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
            if module.is_null() {
                Err(Error::DlOpenError(path.to_string()))
            } else {
                Ok(Module(unsafe { NonNull::new_unchecked(module) }))
            }
        }

        pub fn get_symbol<F: Sized>(&self, name: &str) -> Result<F, Error> {
            let cname = CString::new(name).unwrap();
            let symbol = unsafe { dlsym(self.0.as_ptr(), cname.as_ptr()) };
            if symbol.is_null() {
                return Err(Error::DlSymError(name.to_string()));
            }
            Ok(unsafe { std::mem::transmute_copy::<_, F>(&symbol) })
        }
    }

    impl Drop for Module {
        fn drop(&mut self) {
            unsafe { dlclose(self.0.as_ptr()) };
        }
    }
}

use std::fmt::Display;

pub use linux::*;

#[macro_export]
macro_rules! declare_module {
    ($name:ident,
    $path:literal$(, $fallback:literal)*$(,)?
    ...
    // static
    $($s_vis:vis $s_name:ident: $s_type:ty,)*
    ...
    // function
    $($f_vis:vis fn $f_name:ident($($f_arg:ty),*$(,)?)$( -> $f_ret:ty )?,)*
    ...
    // function with variadic arguments
    $($v_vis:vis fn $v_name:ident($($v_arg:ty),*, ...)$( -> $v_ret:ty )?,)*
    ...
    // extra field (should be `Default` so `try_load` can construct it)
    $($vis:vis $field:ident: $field_ty:ty,)*) => {
        #[derive(Clone)]
        pub struct $name {
            _module: std::rc::Rc<$crate::native::module::Module>,
            $($s_vis $s_name: $s_type,)*
            $($f_vis $f_name: unsafe extern "C" fn ($($f_arg),*)$( -> $f_ret)?,)*
            $($v_vis $v_name: unsafe extern "C" fn ($($v_arg),*, ...)$( -> $v_ret)?,)*
            $($vis $field: $field_ty)*
        }
        impl $name {
            pub fn try_load() -> Result<Self, $crate::native::module::Error> {
                // A library without one of the symbols is an error like a
                // missing library (upstream unwrapped each symbol: a panic
                // where the callers fall back to another backend).
                $crate::native::module::Module::load($path)$(.or_else(|_| $crate::native::module::Module::load($fallback)))*
                .and_then(|module|
                    Ok($name {
                        $($s_name: module.get_symbol::<$s_type>(stringify!($s_name))?,)*
                        $($f_name: module.get_symbol::<unsafe extern "C" fn ($($f_arg),*)$( -> $f_ret)?>(stringify!($f_name))?,)*
                        $($v_name: module.get_symbol::<unsafe extern "C" fn ($($v_arg),*, ...)$( -> $v_ret)?>(stringify!($v_name))?,)*
                        $($field: Default::default(),)*
                        _module: module.into(),
                    })
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Error;

    crate::declare_module!(
        LibcWithMore,
        "libc.so.6",
        ...
        ...
        pub fn getpid() -> libc::c_int,
        pub fn patter_no_such_function_in_libc() -> libc::c_int,
        ...
        ...
    );

    crate::declare_module!(
        NoSuchLibrary,
        "libpatter-no-such-library.so.9",
        ...
        ...
        pub fn getpid() -> libc::c_int,
        ...
        ...
    );

    #[test]
    fn a_missing_symbol_or_library_is_an_error_not_a_panic() {
        assert_eq!(
            LibcWithMore::try_load().err(),
            Some(Error::DlSymError(String::from("patter_no_such_function_in_libc")))
        );
        assert_eq!(
            NoSuchLibrary::try_load().err(),
            Some(Error::DlOpenError(String::from("libpatter-no-such-library.so.9")))
        );
    }
}
