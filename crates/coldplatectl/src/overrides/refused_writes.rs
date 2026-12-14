macro_rules! refused {
    ($write:expr) => {
        #[expect(
            clippy::disallowed_methods,
            reason = "names a listed write, so an entry that names nothing fails"
        )]
        let _ = $write;
    };
}

const _: fn() = || {
    refused!(<crate::octo::OctoGuard>::save);
    refused!(crate::octo::finish_write);
    refused!(<dyn crate::overrides::Port>::send);
    refused!(
        crate::overrides::send_and_confirm as fn(&mut crate::overrides::Direct, &mut _, _) -> _
    );
    refused!(crate::quadro::write::finish_write);
    refused!(crate::quadro::write::write_checked);
};
