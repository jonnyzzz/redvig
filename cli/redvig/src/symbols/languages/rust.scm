; Rust. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(use_declaration argument: [
  (identifier) @import.member
  (scoped_identifier name: (identifier) @import.member) @path
  (use_as_clause path: (scoped_identifier name: (identifier) @import.member) @path)
  (use_wildcard (_) @path "*" @wildcard)
  (scoped_use_list path: (_) @path)
])
(use_list (use_wildcard (_) @path "*" @wildcard))
(use_list [
  (identifier) @import.member
  (scoped_identifier name: (identifier) @import.member) @path
  (use_as_clause path: (identifier) @import.member)
  (use_as_clause path: (scoped_identifier name: (identifier) @import.member) @path)
  (scoped_use_list path: (_) @path)
])
((use_as_clause alias: (identifier) @ignore) (#eq? @ignore "_"))
(use_as_clause alias: (identifier) @import.member)
(use_declaration) @parts
(extern_crate_declaration name: (identifier) @import.member)

(mod_item name: (identifier) @name.module) @def
(mod_item body: (_) @body)
(struct_item name: (type_identifier) @name.struct) @def
(struct_item body: (_) @body)
(union_item name: (type_identifier) @name.union body: (_) @body) @def
(enum_item name: (type_identifier) @name.enum body: (_) @body) @def
(enum_variant name: (identifier) @name.constant) @def
(field_declaration name: (field_identifier) @name.field) @def
(trait_item name: (type_identifier) @name.trait body: (_) @body) @def
; An implementation has no name of its own; what is in it belongs to the type.
(impl_item type: [
  (type_identifier) @owner
  (generic_type type: (type_identifier) @owner)
  (scoped_type_identifier name: (type_identifier) @owner)
  (reference_type type: (type_identifier) @owner)
]) @def
(impl_item trait: [
  (type_identifier) @inherit.member
  (generic_type type: [(type_identifier) @inherit.member (scoped_type_identifier name: (type_identifier) @inherit.member)])
  (scoped_type_identifier name: (type_identifier) @inherit.member)
])
(trait_item bounds: (trait_bounds [
  (type_identifier) @inherit.member
  (generic_type type: (type_identifier) @inherit.member)
  (scoped_type_identifier name: (type_identifier) @inherit.member)
]))
(impl_item body: (declaration_list (function_item name: (identifier) @name.method)))
(trait_item body: (declaration_list [
  (function_item name: (identifier) @name.method)
  (function_signature_item name: (identifier) @name.method)
]))
(function_item name: (identifier) @name.function body: (_) @body) @def @scope
(function_signature_item name: (identifier) @name.function) @def @scope
(const_item name: (identifier) @name.constant) @def
(static_item name: (identifier) @name.variable) @def
(type_item name: (type_identifier) @name.type) @def
(associated_type name: (type_identifier) @name.type) @def
(macro_definition name: (identifier) @name.macro . (macro_rule) @body) @def

[(block) (closure_expression) (match_arm) (for_expression) (if_expression) (while_expression)] @scope
[(let_declaration) (let_condition)] @after
(for_expression value: (_) @outside)
(if_expression alternative: (_) @outside)
(self) @ignore
((type_identifier) @ignore (#eq? @ignore "_"))
(parameter pattern: (identifier) @local)
(closure_parameters (identifier) @local)
(for_expression pattern: (identifier) @local)
(let_declaration pattern: (identifier) @local)
; In a pattern, a small letter begins a variable, and a capital a constant.
((tuple_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((tuple_struct_pattern (identifier) @local . ")") (#match? @local "^[\\p{Ll}_]"))
((tuple_struct_pattern type: (_) (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((slice_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((reference_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((mut_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((ref_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((captured_pattern . (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
((match_pattern (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
; It names a field too.
(field_pattern name: (shorthand_field_identifier) @use)
(field_pattern name: (shorthand_field_identifier) @local)
((field_pattern pattern: (identifier) @local) (#match? @local "^[\\p{Ll}_]"))
(const_parameter name: (identifier) @local)
(type_parameter name: (type_identifier) @ignore)

(call_expression function: [
  (identifier) @call
  (scoped_identifier name: (identifier) @call.member)
  (field_expression field: (field_identifier) @call.member)
  (generic_function function: [
    (identifier) @call
    (scoped_identifier name: (identifier) @call.member)
    (field_expression field: (field_identifier) @call.member)
  ])
])
(macro_invocation macro: [(identifier) @call.member (scoped_identifier name: (identifier) @call.member)])
(attribute (identifier) @other.member)
; What is in front of `::` is a module or a type.
(scoped_identifier path: (identifier) @other.member)
(shorthand_field_initializer (identifier) @other.member)
(scoped_identifier name: (identifier) @other.member)
(scoped_type_identifier path: (identifier) @other.member)
; The arguments of a macro are plain tokens.
; An alternation beside a `.` finds only the first of several, so each has a line.
(token_tree "." . (identifier) @other.member)
(token_tree "::" . (identifier) @other.member)
(token_tree (identifier) @other.member . ":")
(token_tree (identifier) @other.member . "::")
(type_identifier) @type.member
[(field_identifier) (shorthand_field_identifier)] @other.member
[(lifetime (identifier) @ignore) (label (identifier) @ignore)]
(ERROR) @doubt
(identifier) @other

; What each import makes a name mean.
(use_declaration argument: (scoped_identifier path: (_) @bind.from name: (identifier) @bind.item) @bind)
(use_declaration argument: (use_as_clause path: (scoped_identifier path: (_) @bind.from name: (identifier) @bind.item) alias: (identifier) @bind.name) @bind)
(scoped_use_list path: (_) @bind.from) @bind
(use_list (identifier) @bind @bind.item)
(use_list (scoped_identifier path: (_) @bind.from name: (identifier) @bind.item) @bind)
(use_list (use_as_clause path: [(identifier) @bind.item (scoped_identifier path: (_) @bind.from name: (identifier) @bind.item)] alias: (identifier) @bind.name) @bind)
