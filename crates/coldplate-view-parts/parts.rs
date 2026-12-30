//! Slint 1.19 emits one Rust module per subcomponent in dependency order.
//! Compile a prefix separately. Both halves use the original globals, resources
//! and translation tables. Only the second half defines a window.

use i_slint_compiler::generator::rust_code_formatter::write_formatted;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};
use syn::{ImplItem, Item, parse_quote};

fn named(token: &TokenTree, name: &str) -> bool {
    matches!(token, TokenTree::Ident(id) if id == name)
}

// Promote pub(super) fields and methods without changing text inside literals.
fn expose(body: TokenStream, depth: usize) -> TokenStream {
    let mut public = false;
    let mut output = TokenStream::new();
    for token in body {
        let after_pub = public;
        public = named(&token, "pub");
        if let TokenTree::Group(group) = &token {
            if after_pub
                && group.delimiter() == Delimiter::Parenthesis
                && group.stream().to_string() == "super"
            {
                continue;
            }
            if depth > 0 && group.delimiter() == Delimiter::Brace {
                output.extend([TokenTree::Group(Group::new(
                    Delimiter::Brace,
                    expose(group.stream(), depth - 1),
                ))]);
                continue;
            }
        }
        output.extend([token]);
    }
    output
}

pub fn split(app: &Path, window: &Path) {
    let source = fs::read_to_string(app).expect("read generated views");
    let tokens = source
        .parse::<TokenStream>()
        .expect("generated window tokens");
    let mut outer = tokens.into_iter();
    let (
        Some(TokenTree::Ident(keyword)),
        Some(TokenTree::Ident(name)),
        Some(TokenTree::Group(body)),
    ) = (outer.next(), outer.next(), outer.next())
    else {
        panic!("Slint must emit the window module first")
    };
    assert_eq!(keyword, "mod");
    let exports: TokenStream = outer.collect();
    let tokens: Vec<_> = body.stream().into_iter().collect();
    let modules: Vec<_> = tokens
        .iter()
        .enumerate()
        .filter_map(|(n, t)| named(t, "mod").then_some(n))
        .collect();
    let subcomponents = modules.iter().all(|&i| {
        matches!(tokens.get(i + 1), Some(TokenTree::Ident(id)) if id.to_string().starts_with("sc_"))
    });
    assert!(
        modules.len() >= 2 && subcomponents,
        "expected Slint subcomponents in dependency order"
    );
    let start = modules[0];
    let mid = modules[modules.len() / 2];
    let end = tokens
        .windows(3)
        .position(|w| {
            named(&w[0], "pub") && named(&w[1], "struct") && named(&w[2], "SharedGlobals")
        })
        .expect("Slint shared globals after the window");

    // Parse only the small shared declarations, leaving the component bodies opaque.
    let shared: TokenStream = tokens[..start]
        .iter()
        .chain(&tokens[end..])
        .cloned()
        .collect();
    let (header, mut common, mut root) = declarations(shared);

    // Each Slint subcomponent consists of a module followed by its glob import.
    for token in &tokens[start..mid] {
        if named(token, "use") {
            common.extend(quote!(pub));
        }
        if let TokenTree::Group(group) = token {
            let body = expose(group.stream(), 1);
            common.extend(quote!({ #body }));
        } else {
            common.extend([token.clone()]);
        }
    }
    root.extend(tokens[mid..end].iter().cloned());
    let parts = quote! { mod #name { #header #common } pub use #name::*; };
    let ui = quote! { mod #name { #header pub use coldplate_view_parts::*; #root } #exports };
    // Long lines make rustc rescan megabytes for every panic location.
    for (path, code) in [(app, parts), (window, ui)] {
        let mut out = BufWriter::new(fs::File::create(path).expect("create generated views"));
        write_formatted(&code, &mut out).expect("write generated views");
        out.flush().expect("flush generated views");
    }
}

// Both files need the same imports. The shared crate owns all globals, but
// Global<AppWindow> must be implemented where AppWindow is defined.
fn declarations(shared: TokenStream) -> (TokenStream, TokenStream, TokenStream) {
    let file: syn::File = syn::parse2(shared).expect("generated shared declarations");
    let attributes = file.attrs;
    let mut header = quote!(#(#attributes)*);
    let mut common = TokenStream::new();
    let mut root = TokenStream::new();
    for mut item in file.items {
        match &mut item {
            Item::Use(_) => {
                item.to_tokens(&mut header);
                continue;
            }
            Item::Struct(s) => {
                s.vis = parse_quote!(pub);
                for field in &mut s.fields {
                    field.vis = parse_quote!(pub);
                }
            }
            Item::Impl(i) => {
                if let Some((_, path, _)) = &i.trait_ {
                    if path
                        .segments
                        .last()
                        .is_some_and(|part| part.ident == "Global")
                    {
                        item.to_tokens(&mut root);
                        continue;
                    }
                } else {
                    for method in &mut i.items {
                        if let ImplItem::Fn(f) = method {
                            f.vis = parse_quote!(pub);
                        }
                    }
                }
            }
            Item::Static(s) => s.vis = parse_quote!(pub),
            Item::Const(c) => c.vis = parse_quote!(pub),
            _ => (),
        }
        item.to_tokens(&mut common);
    }

    (header, common, root)
}
