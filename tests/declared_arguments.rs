//! Source audit for ledger #5333. Follow local helpers from each Endpoint's invoke
//! and describe separately. This is intentionally a lower bound: no type resolution,
//! macro expansion, computed keys or distinction between branches/verbs of one impl.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Block, Expr, ImplItem, Item, Lit, Type};

type Names = BTreeSet<String>;

#[derive(Default)]
struct Scan {
    reads: Names,
    inputs: Names,
    calls: Names,
    delegated: bool,
}

fn literal(expr: Option<&Expr>) -> Option<String> {
    match expr? {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(s) => Some(s.value()),
            _ => None,
        },
        Expr::Path(p) if p.path.segments.last().unwrap().ident == "SAFE_ARG" => {
            Some(ikigai_gonk::page_assets::SAFE_ARG.into())
        }
        _ => None,
    }
}

// These page helpers are shared across files. Resolve other helpers locally.
const SHARED: &[&str] = &[
    "theme_of",
    "safe_of",
    "page_inputs",
    "page_description",
    "page_action",
    "safe_arg",
    "theme_arg",
];

fn is_inv(expr: &Expr) -> bool {
    matches!(expr, Expr::Path(p) if p.path.is_ident("inv"))
}

impl<'ast> Visit<'ast> for Scan {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        // A locally constructed subrequest's args belong to a different endpoint.
        let args_map = matches!(&*call.receiver, Expr::Field(f)
            if matches!(&f.member, syn::Member::Named(n) if n == "args")
            && matches!(&*f.base, Expr::Field(r) if is_inv(&r.base)));
        if matches!(
            method.as_str(),
            "inline_str" | "inline_arg" | "optional_str" | "optional_arg"
        ) || (args_map && matches!(method.as_str(), "get" | "contains_key"))
        {
            self.reads.extend(literal(call.args.first()));
        }
        if method == "describe" {
            self.delegated = true;
        }
        if call.args.iter().any(is_inv) {
            self.calls.insert(method);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let name = path.path.segments.last().unwrap().ident.to_string();
            match name.as_str() {
                "optional" | "optional_nonblank" => self.reads.extend(literal(call.args.get(1))),
                // The one-argument closures in queue::Params::from and inquiry::place.
                "arg" | "number" if call.args.len() == 1 => {
                    self.reads.extend(literal(call.args.first()))
                }
                "arg" | "string" => self.inputs.extend(literal(call.args.first())),
                "new" if path.path.segments.iter().any(|s| s.ident == "ArgSpec") => {
                    self.inputs.extend(literal(call.args.first()))
                }
                _ => {}
            }
            if let Some(owner) = path.path.segments.iter().rev().nth(1) {
                self.calls.insert(format!("{}::{name}", owner.ident));
            }
            if path.path.segments.len() == 1 || SHARED.contains(&name.as_str()) {
                self.calls.insert(name);
            }
        }
        visit::visit_expr_call(self, call);
    }

    // Page attributes often live inside vec![...].
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("vec") {
            if let Ok(args) = mac.parse_body_with(
                syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated,
            ) {
                for arg in args {
                    self.visit_expr(&arg);
                }
            }
        }
    }
}

fn scan(block: &Block, helpers: &BTreeMap<String, &Block>) -> Scan {
    let mut found = Scan::default();
    found.visit_block(block);
    let mut seen = Names::new();
    while let Some(name) = found.calls.pop_first() {
        if seen.insert(name.clone()) {
            if let Some(body) = helpers.get(&name) {
                found.visit_block(body);
            }
        }
    }
    found
}

fn sources(dir: &Path, files: &mut BTreeMap<String, syn::File>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.insert(
                path.display().to_string(),
                syn::parse_file(&std::fs::read_to_string(path).unwrap()).unwrap(),
            );
        }
    }
}

#[test]
fn endpoints_declare_the_arguments_they_read() {
    let mut files = BTreeMap::new();
    sources(Path::new("src"), &mut files);
    let mut shared = BTreeMap::new();
    for file in files.values() {
        for item in &file.items {
            if let Item::Fn(f) = item {
                let name = f.sig.ident.to_string();
                if SHARED.contains(&name.as_str()) {
                    shared.insert(name, &*f.block);
                }
            }
        }
    }
    let mut missing = Vec::new();
    for (path, file) in &files {
        let mut helpers = shared.clone();
        for item in &file.items {
            if let Item::Fn(f) = item {
                helpers.insert(f.sig.ident.to_string(), &*f.block);
            }
            let Item::Impl(i) = item else { continue };
            if i.trait_.is_some() {
                continue;
            }
            let Type::Path(ty) = &*i.self_ty else {
                continue;
            };
            let owner = &ty.path.segments.last().unwrap().ident;
            for method in &i.items {
                let ImplItem::Fn(f) = method else { continue };
                let name = if f.sig.receiver().is_some() {
                    f.sig.ident.to_string()
                } else {
                    format!("{owner}::{}", f.sig.ident)
                };
                helpers.insert(name, &f.block);
            }
        }
        for item in &file.items {
            let Item::Impl(i) = item else { continue };
            if !i
                .trait_
                .as_ref()
                .is_some_and(|(_, p, _)| p.segments.last().unwrap().ident == "Endpoint")
            {
                continue;
            }
            let Type::Path(ty) = &*i.self_ty else {
                continue;
            };
            let method = |name: &str| {
                i.items.iter().find_map(|m| match m {
                    ImplItem::Fn(f) if f.sig.ident == name => Some(&f.block),
                    _ => None,
                })
            };
            let reads: Names = ["invoke", "invoke_body"]
                .into_iter()
                .filter_map(method)
                .flat_map(|body| scan(body, &helpers).reads)
                .collect();
            let contract = method("describe")
                .map(|b| scan(b, &helpers))
                .unwrap_or_default();
            // A forwarding wrapper's inputs come from the wrapped endpoint.
            if contract.delegated {
                continue;
            }
            for key in reads.difference(&contract.inputs) {
                if !matches!(
                    key.as_str(),
                    "as" | "content-type" | "principal" | "client" | "received"
                ) {
                    missing.push(format!(
                        "{path} {}: {key}",
                        ty.path.segments.last().unwrap().ident
                    ));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "undeclared reads:\n{}",
        missing.join("\n")
    );
}
