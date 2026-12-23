//! Bottom-up expression checks. Neither a long operator chain nor a flat
//! conditional chain should consume the native or wasm call stack.

use super::*;

fn result(inputs: &[Type], element: Element) -> Type {
    let mut arrays = inputs.iter().filter_map(|ty| ty.dimensions());
    if let Some(mut dimensions) = arrays.next() {
        for other in arrays {
            dimensions.rank = dimensions.rank.or(other.rank);
            dimensions.lengths = dimensions.lengths.or(other.lengths);
            for (axis, flag) in dimensions.coordinates.iter_mut().zip(other.coordinates) {
                *axis = match (*axis, flag) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                };
            }
        }
        if inputs.contains(&Unknown) {
            for axis in &mut dimensions.coordinates {
                if *axis == Some(false) {
                    *axis = None;
                }
            }
        }
        Known(Array(element, dimensions))
    } else if inputs.contains(&Unknown) {
        Unknown
    } else {
        Known(Variable(element))
    }
}

pub(super) fn ungroup(file: &Parsed<'_>, mut id: ExprId) -> ExprId {
    while let ExprKind::Group(inner) = file[id].kind {
        id = inner;
    }
    id
}

pub(super) fn literal_number(file: &Parsed<'_>, mut id: ExprId) -> Option<f64> {
    let mut sign = 1.0;
    loop {
        id = ungroup(file, id);
        match file[id].kind {
            ExprKind::Unary { op, value } if op.text == "-" => {
                id = value;
                sign = -sign;
            }
            ExprKind::Literal(t) if t.kind == TokenKind::Number => {
                return Some(sign * t.text.parse::<f64>().unwrap());
            }
            ExprKind::Literal(t) if t.kind == TokenKind::Word => {
                return Some(sign * crate::checker::numeric_word(t.text));
            }
            _ => return None,
        }
    }
}

impl Checker {
    pub(super) fn expression(&mut self, file: &Parsed<'_>, root: ExprId) -> Type {
        enum Step {
            Visit(ExprId),
            Apply(ExprId, usize),
        }
        use Step::{Apply, Visit};
        let mut work = vec![Visit(root)];
        let mut types = Vec::new();
        while let Some(step) = work.pop() {
            match step {
                Visit(id) => {
                    work.push(Apply(id, types.len()));
                    match &file[id].kind {
                        ExprKind::Group(x) | ExprKind::Unary { value: x, .. } => {
                            work.push(Visit(*x))
                        }
                        ExprKind::Binary { left, right, .. } => {
                            work.extend([Visit(*right), Visit(*left)])
                        }
                        ExprKind::Conditional {
                            condition,
                            then_value,
                            else_value,
                        } => {
                            work.extend([
                                Visit(*else_value),
                                Visit(*then_value),
                                Visit(*condition),
                            ]);
                        }
                        ExprKind::Array(ids) | ExprKind::List(ids) => {
                            work.extend(ids.iter().rev().copied().map(Visit))
                        }
                        ExprKind::Index { base, selections } => {
                            work.extend(selections.iter().rev().map(|s| Visit(s.value)));
                            work.push(Visit(*base));
                        }
                        ExprKind::Range { first, last } => {
                            work.extend(last.iter().chain(first).copied().map(Visit))
                        }
                        ExprKind::Call { args, named, .. } => {
                            work.extend(named.iter().rev().map(|a| Visit(a.value)));
                            work.extend(args.iter().rev().copied().map(Visit));
                        }
                        _ => {}
                    }
                }
                Apply(id, base) => {
                    let ty = self.apply(file, id, &types[base..]);
                    types.truncate(base);
                    types.push(ty);
                }
            }
        }
        types[0]
    }

    fn apply(&mut self, file: &Parsed<'_>, id: ExprId, types: &[Type]) -> Type {
        let expr = &file[id];
        let at = expr.start;
        match &expr.kind {
            ExprKind::Literal(t) => match t.kind {
                TokenKind::String => TEXT,
                TokenKind::Length | TokenKind::Color => self.mismatch(at),
                _ => NUMBER,
            },
            ExprKind::Ref(path) => self.lookup(path, false).ty,
            ExprKind::Group(_) => types[0],
            ExprKind::Unary { op, .. } => {
                if types[0].number() {
                    result(types, Element::Number)
                } else {
                    self.mismatch(op.start)
                }
            }
            ExprKind::Binary { op, .. } => self.binary(*op, types[0], types[1]),
            ExprKind::Conditional { condition, .. } => {
                if !types[0].number() {
                    return self.mismatch(file[*condition].start);
                }
                if !types[1].value() || !types[2].value() || !types[1].compatible(types[2]) {
                    return self.mismatch(at);
                }
                if types[0].conflicts(types[1])
                    || types[0].conflicts(types[2])
                    || types[1].conflicts(types[2])
                {
                    self.error("E5003", at);
                    return Unknown;
                }
                result(types, types[1].element())
            }
            ExprKind::Array(ids) | ExprKind::List(ids) => {
                let mut element = Element::Unknown;
                for (&child, &ty) in ids.iter().zip(types) {
                    if !ty.scalar() || !ty.compatible(Known(Variable(element))) {
                        return self.mismatch(file[child].start);
                    }
                    if element == Element::Unknown {
                        element = ty.element()
                    }
                }
                Known(Array(
                    element,
                    Dimensions::known(&[ids.len() as u64], &[false]),
                ))
            }
            ExprKind::Call { name, args, named } => self.call(file, *name, args, named, types),
            ExprKind::Index { selections, .. } => {
                self.index(file, at, types[0], selections, &types[1..])
            }
            ExprKind::Range { first, last } => {
                for (&bound, ty) in first.iter().chain(last).zip(types) {
                    if !ty.scalar_number() {
                        self.mismatch(file[bound].start);
                    }
                }
                Type::Range
            }
            ExprKind::Parent | ExprKind::Record(_) => self.mismatch(at),
        }
    }

    pub(super) fn index(
        &mut self,
        file: &Parsed<'_>,
        at: Position,
        base: Type,
        selections: &[crate::parser::Selection<'_>],
        types: &[Type],
    ) -> Type {
        let mut out = Dimensions::default();
        if let Some(dims) = base.dimensions() {
            if dims.rank.is_some_and(|rank| rank != selections.len()) {
                self.error("E4009", at);
                return Unknown;
            }
        } else if base != Unknown {
            return self.mismatch(at);
        }
        let mut remaining = 0;
        for (i, (selection, &ty)) in selections.iter().zip(types).enumerate() {
            let coordinates = base
                .dimensions()
                .and_then(|d| d.coordinates.get(i).copied().flatten());
            if let Some(axis) = selection.coordinate
                && (["x", "y", "z", "t"].get(i) != Some(&axis.text) || coordinates == Some(false))
            {
                return self.mismatch(at);
            }
            if ty == Type::Range {
                if let Some(axis) = out.coordinates.get_mut(remaining) {
                    *axis = coordinates;
                }
                remaining += 1;
            } else if !ty.scalar_number() {
                self.mismatch(file[selection.value].start);
            }
        }
        if remaining == 0 {
            Known(Variable(base.element()))
        } else {
            out.rank = Some(remaining);
            Known(Array(base.element(), out))
        }
    }

    pub(super) fn binary(&mut self, op: Token<'_>, a: Type, b: Type) -> Type {
        let cmp = matches!(op.text, "==" | "!=" | "<" | "<=" | ">" | ">=");
        if !a.value()
            || !b.value()
            || !a.compatible(b)
            || [a, b].iter().any(|t| t.element() == Element::Complex)
            || (!cmp && !matches!(op.text, "+" | "+=") && (!a.number() || !b.number()))
        {
            return self.mismatch(op.start);
        }
        if a.conflicts(b) {
            self.error("E5003", op.start);
            return Unknown;
        }
        let element = if cmp || a.number() && b.number() {
            Element::Number
        } else {
            Element::Text
        };
        result(&[a, b], element)
    }

    pub(super) fn integer_bound(&mut self, file: &Parsed<'_>, id: ExprId) {
        if literal_number(file, id).is_some_and(|n| n.fract() != 0.0) {
            self.mismatch(file[id].start);
        }
    }

    fn call(
        &mut self,
        file: &Parsed<'_>,
        name: Token<'_>,
        args: &[ExprId],
        named: &[NamedValue<'_>],
        types: &[Type],
    ) -> Type {
        let Some(params) = builtin_parameters(name.text) else {
            if let Some(sig) = self.project.functions.get(name.text) {
                if args.len() != sig.inputs + sig.parameters.len() || !named.is_empty() {
                    self.error("E4010", name.start);
                    return Unknown;
                }
            } else if !self.pure
                && (self.complete || crate::help::check_function_name(name).is_err())
            {
                self.error("E3001", name.start);
                return Unknown;
            }
            for (&arg, &ty) in args.iter().zip(types) {
                if !ty.value() || ty == TEXT {
                    return self.mismatch(file[arg].start);
                }
            }
            return Unknown;
        };
        let bad = |this: &mut Self| {
            this.error("E4010", name.start);
            Unknown
        };
        if types.len() > params.len() {
            return bad(self);
        }
        let mut slots = Vec::with_capacity(types.len());
        for (i, param) in params.iter().enumerate().take(args.len()) {
            if param.named {
                return bad(self);
            }
            slots.push(i);
        }
        for arg in named {
            let Some(i) = params
                .iter()
                .position(|p| p.named && p.name == arg.name.text)
            else {
                return bad(self);
            };
            if slots.contains(&i) {
                return bad(self);
            }
            slots.push(i);
        }
        if params
            .iter()
            .enumerate()
            .any(|(i, p)| !p.optional && !slots.contains(&i))
        {
            return bad(self);
        }
        let ids = args
            .iter()
            .copied()
            .chain(named.iter().map(|arg| arg.value));
        for ((id, &ty), slot) in ids.zip(types).zip(slots) {
            let param = &params[slot];
            if let Some(rank) = ty.dimensions().and_then(|d| d.rank)
                && !param.dims.is_empty()
                && !param.dims.contains(&rank)
            {
                return bad(self);
            }
            if param.kind == "integer"
                && literal_number(file, id).is_some_and(|n| {
                    n.fract() != 0.0 || n < 0.0 || (param.name == "bins" && n == 0.0)
                })
            {
                return bad(self);
            }
            if matches!(name.text, "xvalues" | "yvalues")
                && ty.dimensions().is_some_and(|d| {
                    d.coordinates[usize::from(name.text == "yvalues")] == Some(false)
                })
            {
                return self.mismatch(file[id].start);
            }
            if matches!(param.kind, "object" | "folder")
                && !matches!(file[ungroup(file, id)].kind, ExprKind::Ref(_))
            {
                return bad(self);
            }
            if ty == Unknown {
                continue;
            }
            let valid = match param.kind {
                "value" => ty.number(),
                "number" | "integer" => ty.scalar_number(),
                "string" => ty == TEXT || ty == Known(Variable(Element::Unknown)),
                "object" => matches!(ty, Known(Array(..) | Folder)),
                "folder" => ty == Known(Folder),
                "array" if matches!(ty, Known(Array(..))) => match name.text {
                    "count" | "textcells" => {
                        ty.element() != Element::Number && ty.element() != Element::Complex
                    }
                    "sum" | "max" | "histogram" => ty.number(),
                    _ => true,
                },
                _ => false,
            };
            if !valid {
                return self.mismatch(file[id].start);
            }
        }
        let first = types.first().copied().unwrap_or(Unknown);
        match name.text {
            "sum" | "max" | "num" => NUMBER,
            "nameof" | "str" => TEXT,
            "arrays" | "folders" => Type::Collection,
            "ramp" | "histogram" | "count" | "textcells" => {
                let mut dims = Dimensions::rank(1);
                dims.coordinates[0] = Some(matches!(name.text, "ramp" | "histogram"));
                Known(Array(
                    if name.text == "textcells" {
                        Element::Text
                    } else {
                        Element::Number
                    },
                    dims,
                ))
            }
            "zeros" | "fill" => {
                let mut dims = Dimensions::rank(args.len() - usize::from(name.text == "fill"));
                dims.coordinates.fill(Some(false));
                Known(Array(Element::Number, dims))
            }
            "repeat" => Known(Array(first.element(), Dimensions::rank(2))),
            "values" => {
                let mut dims = first.dimensions().unwrap_or_default();
                dims.coordinates.fill(Some(false));
                Known(Array(first.element(), dims))
            }
            "index" | "xvalues" | "yvalues" => Known(Array(
                Element::Number,
                first.dimensions().unwrap_or_default(),
            )),
            _ => result(&[first], Element::Number),
        }
    }
}
