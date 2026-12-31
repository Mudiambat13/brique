//! Generic structs and enums. `Pair<Int, String>` is an ordinary struct, made
//! from the declaration the first time that type is named. The declaration
//! itself is checked through one copy whose arguments are its own parameters,
//! and that copy also serves to infer the arguments of a value being built.

use std::collections::{HashMap, HashSet};

use brique_ast as ast;
use brique_diagnostics::{Diagnostic, Span};
use brique_types::Type;

use crate::{module_of, Checker, EnumInfo, StructInfo, BUILTIN_ENUMS, MAX_STRUCTS};

/// Longest name of a copy of a generic type.
const MAX_TYPE_NAME: usize = 1024;
/// Most fields and variant payloads over all copies of generic types.
const MAX_INSTANCE_MEMBERS: usize = 10_000;

pub(crate) enum TypeDecl {
    Struct(ast::StructDecl),
    Enum(ast::EnumDecl),
}

impl TypeDecl {
    fn name(&self) -> &ast::Ident {
        match self {
            TypeDecl::Struct(d) => &d.name,
            TypeDecl::Enum(d) => &d.name,
        }
    }

    fn type_params(&self) -> &[ast::TypeParam] {
        match self {
            TypeDecl::Struct(d) => &d.type_params,
            TypeDecl::Enum(d) => &d.type_params,
        }
    }

    fn members(&self) -> usize {
        match self {
            TypeDecl::Struct(d) => d.fields.len(),
            TypeDecl::Enum(d) => d.variants.iter().map(|v| 1 + v.payload.len()).sum(),
        }
    }
}

pub(crate) struct Template {
    pub(crate) decl: TypeDecl,
    /// The declaration has errors: its copies are unusable and stay silent.
    broken: bool,
}

/// What a copy was made from.
pub(crate) struct Made {
    pub(crate) base: String,
    pub(crate) args: Vec<Type>,
}

#[derive(Default)]
pub(crate) struct Types {
    pub(crate) templates: HashMap<String, Template>,
    /// Template keys in declaration order.
    order: Vec<String>,
    /// Every copy, by its key (`Pair<Int, String>`).
    pub(crate) made: HashMap<String, Made>,
    made_order: Vec<String>,
    /// Copies whose members are not written yet.
    queue: Vec<String>,
    expanding: bool,
    members: usize,
    full: bool,
    /// Declarations whose copies have been reported for their shape.
    misshapen: HashSet<String>,
    /// Copies of enums, in table order (after the hidden enums of traits).
    pub(crate) enums: Vec<String>,
    /// How many copies have had their shape checked.
    shaped: usize,
}

/// `Pair<Int, String>`.
fn copy_key(base: &str, args: &[Type]) -> String {
    let args: Vec<String> = args.iter().map(Type::to_string).collect();
    format!("{base}<{}>", args.join(", "))
}

impl Checker {
    pub(crate) fn declare_template(&mut self, decl: TypeDecl) {
        let key = decl.name().name.clone();
        self.types.order.push(key.clone());
        self.types.templates.insert(
            key,
            Template {
                decl,
                broken: false,
            },
        );
    }

    pub(crate) fn is_struct_template(&self, key: &str) -> bool {
        matches!(
            self.types.templates.get(key),
            Some(Template {
                decl: TypeDecl::Struct(_),
                ..
            })
        )
    }

    pub(crate) fn is_enum_template(&self, key: &str) -> bool {
        matches!(
            self.types.templates.get(key),
            Some(Template {
                decl: TypeDecl::Enum(_),
                ..
            })
        )
    }

    /// The type parameter names of the generic type `key`.
    pub(crate) fn template_params(&self, key: &str) -> Vec<String> {
        self.types.templates.get(key).map_or_else(Vec::new, |t| {
            t.decl
                .type_params()
                .iter()
                .map(|p| p.name.name.clone())
                .collect()
        })
    }

    /// The key a generic type's methods are filed under: `Pair` for
    /// `Pair<Int, String>`, and `key` itself for any other type.
    pub(crate) fn base_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.types.made.get(key).map_or(key, |m| &m.base)
    }

    /// The type arguments of `key`, if it is a copy of `base`, by parameter.
    pub(crate) fn copy_arguments(&self, base: &str, key: &str) -> HashMap<String, Type> {
        match self.types.made.get(key) {
            Some(made) if made.base == base => self
                .template_params(base)
                .into_iter()
                .zip(made.args.iter().cloned())
                .collect(),
            _ => HashMap::new(),
        }
    }

    /// The copy of `base` whose arguments are its own parameters.
    pub(crate) fn opaque_key(&self, base: &str) -> String {
        let args: Vec<Type> = self
            .template_params(base)
            .into_iter()
            .map(Type::Param)
            .collect();
        copy_key(base, &args)
    }

    /// Check every generic declaration once, through its opaque copy.
    pub(crate) fn check_templates(&mut self) {
        for base in self.types.order.clone() {
            let decl = &self.types.templates[&base].decl;
            let name = decl.name().clone();
            let params: Vec<ast::TypeParam> = decl.type_params().to_vec();
            let used = |wanted: &str| {
                let mut todo: Vec<&ast::TypeRef> = match decl {
                    TypeDecl::Struct(d) => d.fields.iter().map(|f| &f.ty).collect(),
                    TypeDecl::Enum(d) => d.variants.iter().flat_map(|v| &v.payload).collect(),
                };
                while let Some(t) = todo.pop() {
                    if t.name == wanted {
                        return true;
                    }
                    todo.extend(&t.args);
                }
                false
            };
            let unused: Vec<bool> = params.iter().map(|p| !used(&p.name.name)).collect();
            let errors = self.diags.len();
            self.cur_mod = module_of(&base).to_string();
            let mut seen = Vec::new();
            for (p, unused) in params.iter().zip(unused) {
                let param = &p.name.name;
                if seen.contains(&param) {
                    self.error(Diagnostic::error(
                        format!("type parameter `{param}` is declared more than once"),
                        p.name.span,
                    ));
                } else if self.is_type_name(param) {
                    self.error(Diagnostic::error(
                        format!(
                            "`{param}` is already a type: give the type parameter another name"
                        ),
                        p.name.span,
                    ));
                } else if unused {
                    self.error(Diagnostic::error(
                        format!("type parameter `{param}` is used by no field or variant"),
                        p.name.span,
                    ));
                }
                seen.push(param);
            }
            if self.diags.len() == errors {
                let args = seen.iter().map(|p| Type::Param((*p).clone())).collect();
                self.instantiate(&base, args, name.span);
            }
            if self.diags.len() != errors {
                self.types
                    .templates
                    .get_mut(&base)
                    .expect("declared")
                    .broken = true;
                let key = self.opaque_key(&base);
                if let Some(i) = self.structs.get_mut(&key) {
                    i.ok = false;
                }
                if let Some(i) = self.enums.get_mut(&key) {
                    i.ok = false;
                }
            }
        }
        self.cur_mod = String::new();
    }

    /// The type `base<args>`, making it if this is the first time it is named.
    /// `None` if a limit was reached (and reported).
    pub(crate) fn instantiate(&mut self, base: &str, args: Vec<Type>, span: Span) -> Option<Type> {
        let template = self.types.templates.get(base)?;
        let is_struct = matches!(template.decl, TypeDecl::Struct(_));
        let members = template.decl.members();
        if args.iter().any(|a| self.too_large(a)) {
            self.too_large_error(span);
            return None;
        }
        let key = copy_key(base, &args);
        let ty = if is_struct {
            Type::Struct(key.clone())
        } else {
            Type::Enum(key.clone())
        };
        if self.types.made.contains_key(&key) {
            return Some(ty);
        }
        if key.len() > MAX_TYPE_NAME {
            self.too_large_error(span);
            return None;
        }
        let total = self.struct_list.len()
            + self.enum_list.len()
            + self.trait_list.len()
            + self.types.enums.len();
        if total >= MAX_STRUCTS || self.types.members + members > MAX_INSTANCE_MEMBERS {
            if !self.types.full {
                self.types.full = true;
                self.error(
                    Diagnostic::error("generic types are used with too many different types", span)
                        .with_note("a generic type that holds a bigger copy of itself never ends"),
                );
            }
            return None;
        }
        self.types.members += members;
        if is_struct {
            self.structs.insert(
                key.clone(),
                StructInfo {
                    index: self.struct_list.len() as u32,
                    fields: Vec::new(),
                    ok: false,
                },
            );
            self.struct_list.push(key.clone());
        } else {
            // after the built-ins, the user's enums and those of the traits
            let index = BUILTIN_ENUMS
                + (self.enum_list.len() + self.trait_list.len() + self.types.enums.len()) as u32;
            self.enums.insert(
                key.clone(),
                EnumInfo {
                    index,
                    variants: Vec::new(),
                    ok: false,
                },
            );
            self.types.enums.push(key.clone());
        }
        self.types.made.insert(
            key.clone(),
            Made {
                base: base.to_string(),
                args,
            },
        );
        self.types.made_order.push(key.clone());
        self.types.queue.push(key);
        // Members may name further copies: write them in a loop, not by
        // recursion, so that a long chain cannot overflow the stack.
        if !self.types.expanding {
            self.types.expanding = true;
            while let Some(key) = self.types.queue.pop() {
                self.expand(&key);
            }
            self.types.expanding = false;
        }
        Some(ty)
    }

    fn too_large_error(&mut self, span: Span) {
        self.error(Diagnostic::error("this type is too large", span).with_note(
            "a generic type or function that uses itself with a bigger type never ends",
        ));
    }

    /// Write the members of the copy `key`.
    fn expand(&mut self, key: &str) {
        let made = &self.types.made[key];
        let (base, args) = (made.base.clone(), made.args.clone());
        let template = &self.types.templates[&base];
        if template.broken {
            return;
        }
        let by_name: HashMap<String, Type> = template
            .decl
            .type_params()
            .iter()
            .map(|p| p.name.name.clone())
            .zip(args)
            .collect();
        let (structure, enumeration) = match &template.decl {
            TypeDecl::Struct(d) => (Some(d.clone()), None),
            TypeDecl::Enum(d) => (None, Some(d.clone())),
        };
        let params = std::mem::replace(&mut self.type_params, by_name);
        let module = std::mem::replace(&mut self.cur_mod, module_of(&base).to_string());
        if let Some(d) = structure {
            let (fields, ok) = self.struct_fields(&d);
            let info = self.structs.get_mut(key).expect("registered");
            info.fields = fields;
            info.ok = ok;
        }
        if let Some(d) = enumeration {
            let (variants, ok) = self.enum_variants(&d);
            let info = self.enums.get_mut(key).expect("registered");
            info.variants = variants;
            info.ok = ok;
        }
        self.type_params = params;
        self.cur_mod = module;
    }

    /// Whether to report a problem with the shape of `key`: once is enough
    /// for all the copies of one declaration.
    pub(crate) fn first_shape_error(&mut self, key: &str) -> bool {
        match self.types.made.get(key) {
            Some(made) => self.types.misshapen.insert(made.base.clone()),
            None => true,
        }
    }

    /// Copies made since the last call, with where their declaration is, for
    /// the checks every type goes through.
    pub(crate) fn new_copies(&mut self) -> Vec<(String, Span, bool)> {
        let from = std::mem::replace(&mut self.types.shaped, self.types.made_order.len());
        self.types.made_order[from..]
            .iter()
            .map(|key| {
                let decl = &self.types.templates[&self.types.made[key].base].decl;
                let is_struct = matches!(decl, TypeDecl::Struct(_));
                (key.clone(), decl.name().span, is_struct)
            })
            .collect()
    }
}
