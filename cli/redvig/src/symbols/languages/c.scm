; C. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(preproc_include path: [(string_literal) (system_lib_string)] @path)

(function_definition body: (_) @body) @top @scope
(declaration) @def
(type_definition) @def
(field_declaration) @def
(parameter_declaration) @param
(struct_specifier name: (type_identifier) @name.struct body: (_) @body) @def
(union_specifier name: (type_identifier) @name.union body: (_) @body) @def
(enum_specifier name: (type_identifier) @name.enum body: (_) @body) @def
(type_definition type: (_ body: (_) @body))
(enumerator name: (identifier) @name.constant) @def
(preproc_def name: (identifier) @name.macro) @def
(preproc_function_def name: (identifier) @name.macro value: (_)? @body) @def @scope
(preproc_params (identifier) @local)
(init_declarator value: (initializer_list) @body)
; `extern int total;` in a function.
((declaration (storage_class_specifier) @_extern declarator: [
  (identifier) @global
  (pointer_declarator declarator: (identifier) @global)
  (array_declarator declarator: (identifier) @global)
]) (#eq? @_extern "extern"))

; A declarator nests pointers, arrays, and functions around the name.
(function_declarator declarator: (identifier) @name.function)
(_ declarator: (identifier) @name.variable)
(_ declarator: (field_identifier) @name.field)
(_ declarator: (type_identifier) @name.type)

((storage_class_specifier) @private (#eq? @private "static"))

[
  (compound_statement)
  (for_statement)
] @scope

; The names in a prototype, or in the type of a function pointer, are of these brackets alone.
(declaration declarator: [
  (function_declarator parameters: (_) @scope)
  (pointer_declarator declarator: (function_declarator parameters: (_) @scope))
  (pointer_declarator declarator: (pointer_declarator declarator: (function_declarator parameters: (_) @scope)))
  (init_declarator declarator: (function_declarator parameters: (_) @scope))
  (init_declarator declarator: (pointer_declarator declarator: (function_declarator parameters: (_) @scope)))
])
(field_declaration declarator: [
  (function_declarator parameters: (_) @scope)
  (pointer_declarator declarator: (function_declarator parameters: (_) @scope))
  (pointer_declarator declarator: (pointer_declarator declarator: (function_declarator parameters: (_) @scope)))
])
(parameter_declaration declarator: [
  (function_declarator parameters: (_) @scope)
  (pointer_declarator declarator: (function_declarator parameters: (_) @scope))
  (pointer_declarator declarator: (pointer_declarator declarator: (function_declarator parameters: (_) @scope)))
])

; A macro can have the name of a variable: `min = min(a, b)`.
(call_expression function: (identifier) @call.member)
(call_expression function: (field_expression field: (field_identifier) @call.member))
(type_identifier) @type.member
(field_identifier) @other.member
(preproc_ifdef name: (identifier) @other.member)
(preproc_defined (identifier) @other.member)
(preproc_if condition: (identifier) @other.member)
((preproc_call directive: (preproc_directive) @_undef argument: (preproc_arg) @other.member) (#match? @_undef "undef"))
; `container_of(work, struct job, work)`: no function has a type as an argument, so this can be a field.
(argument_list (ERROR)) @doubt
((argument_list (call_expression function: (identifier) @_typeof)) @doubt (#any-of? @_typeof "typeof" "__typeof__" "__typeof" "typeof_member"))
; `list_for_each_entry(node, head, node)`, and with `&list, list`: twice the same name.
((call_expression function: (identifier) @_each arguments: (argument_list [(identifier) @_same (pointer_expression argument: (identifier) @_same)] (identifier) @other.member .))
  (#match? @_each "each|entry") (#eq? @_same @other.member))
(macro_type_specifier (ERROR)) @doubt
(ERROR) @doubt
((identifier) @ignore (#any-of? @ignore "struct" "union" "enum"))
(identifier) @other
