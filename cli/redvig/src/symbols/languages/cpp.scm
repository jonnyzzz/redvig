; C++, also of headers with the extension .h (languages.rs). What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(preproc_include path: [(string_literal) (system_lib_string)] @path)

(namespace_definition name: [(namespace_identifier) @name.module (nested_namespace_specifier (namespace_identifier) @name.module .)] body: (_) @body) @def
(namespace_definition name: (nested_namespace_specifier (nested_namespace_specifier (namespace_identifier) @name.module .) .))
(function_definition body: (_) @body) @def @scope
(function_definition) @def @scope
(declaration) @def
(type_definition) @def
(field_declaration) @def
(alias_declaration name: (type_identifier) @name.type) @def
(concept_definition name: (identifier) @name.type) @def
[(parameter_declaration) (optional_parameter_declaration) (variadic_parameter_declaration)] @param
(class_specifier name: [(type_identifier) @name.class (template_type name: (type_identifier) @name.class) (qualified_identifier scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)] name: (type_identifier) @name.class)] body: (_) @body) @def
(struct_specifier name: [(type_identifier) @name.struct (template_type name: (type_identifier) @name.struct) (qualified_identifier scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)] name: (type_identifier) @name.struct)] body: (_) @body) @def
(union_specifier name: (type_identifier) @name.union body: (_) @body) @def
(enum_specifier name: (type_identifier) @name.enum body: (_) @body) @def
(type_definition type: (_ body: (_) @body))
(enumerator name: (identifier) @name.constant) @def
(preproc_def name: (identifier) @name.macro) @def
(preproc_function_def name: (identifier) @name.macro value: (_)? @body) @def @scope
(preproc_params (identifier) @local)
(init_declarator value: (initializer_list) @body)
[(type_parameter_declaration (type_identifier) @ignore) (variadic_type_parameter_declaration (type_identifier) @ignore) (optional_type_parameter_declaration name: (type_identifier) @ignore)]

(base_class_clause [
  (type_identifier) @inherit
  (template_type name: (type_identifier) @inherit)
  (qualified_identifier name: [(type_identifier) @inherit (template_type name: (type_identifier) @inherit)])
  (qualified_identifier name: (qualified_identifier name: [(type_identifier) @inherit (template_type name: (type_identifier) @inherit)]))
])

; `Shop(int size);` in a class: no type before it.
(field_declaration_list [
  (declaration !type declarator: (function_declarator declarator: (identifier) @name.constructor))
  (function_definition !type declarator: (function_declarator declarator: (identifier) @name.constructor))
  (template_declaration [
    (declaration !type declarator: (function_declarator declarator: (identifier) @name.constructor))
    (function_definition !type declarator: (function_declarator declarator: (identifier) @name.constructor))
    (_ declarator: (function_declarator declarator: [(identifier) (operator_name)] @name.method))
  ])
  (_ declarator: (function_declarator declarator: (operator_name) @name.method))
  (_ declarator: (_ (function_declarator declarator: (operator_name) @name.method)))
])
; A declarator nests pointers, arrays, and functions around the name.
(function_declarator declarator: [
  (identifier) @name.function
  (operator_name) @name.function
  (template_function name: (identifier) @name.function)
  (field_identifier) @name.method
  (destructor_name) @name.method
])
; `void Shop::open()`, `void store::Shop<T>::open()`
(function_declarator declarator: (qualified_identifier
  scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)]
  name: [(identifier) @name.method (destructor_name) @name.method (operator_name) @name.method (template_function name: (identifier) @name.method)]))
(function_declarator declarator: (qualified_identifier name: (qualified_identifier
  scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)]
  name: [(identifier) @name.method (destructor_name) @name.method (operator_name) @name.method (template_function name: (identifier) @name.method)])))
(function_declarator declarator: (qualified_identifier name: (qualified_identifier name: (qualified_identifier
  scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)]
  name: [(identifier) @name.method (destructor_name) @name.method (operator_name) @name.method]))))
; `int Shop::count = 0;`
(_ declarator: (qualified_identifier scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)] name: (identifier) @name.variable))
(_ declarator: (qualified_identifier name: (qualified_identifier scope: [(namespace_identifier) @owner (template_type name: (type_identifier) @owner)] name: (identifier) @name.variable)))
(_ declarator: (identifier) @name.variable)
(_ declarator: (field_identifier) @name.field)
(_ declarator: (type_identifier) @name.type)
[(reference_declarator (identifier) @name.variable) (variadic_declarator (identifier) @name.variable)]
(reference_declarator (field_identifier) @name.field)
(structured_binding_declarator (identifier) @name.variable)

; In a class, `static` is about something else.
((translation_unit (function_definition (storage_class_specifier) @private)) (#eq? @private "static"))
((declaration_list (function_definition (storage_class_specifier) @private)) (#eq? @private "static"))
((preproc_if (function_definition (storage_class_specifier) @private)) (#eq? @private "static"))
((preproc_ifdef (function_definition (storage_class_specifier) @private)) (#eq? @private "static"))
((preproc_else (function_definition (storage_class_specifier) @private)) (#eq? @private "static"))
((declaration (storage_class_specifier) @private) (#eq? @private "static"))

[
  (compound_statement)
  (for_statement)
  (for_range_loop)
  (lambda_expression)
  (catch_clause)
] @scope

(call_expression function: [
  (identifier) @call
  (template_function name: (identifier) @call)
  (field_expression field: [(field_identifier) @call.member (template_method name: (field_identifier) @call.member)])
  (qualified_identifier name: [(identifier) @call.member (template_function name: (identifier) @call.member)])
  (qualified_identifier name: (qualified_identifier name: [(identifier) @call.member (template_function name: (identifier) @call.member)]))
  (qualified_identifier name: (qualified_identifier name: (qualified_identifier name: [(identifier) @call.member (template_function name: (identifier) @call.member)])))
])
(new_expression type: [(type_identifier) @call.member (template_type name: (type_identifier) @call.member) (qualified_identifier name: (type_identifier) @call.member)])
(type_identifier) @type.member
(namespace_identifier) @other.member
(field_identifier) @other.member
(preproc_ifdef name: (identifier) @other.member)
(preproc_defined (identifier) @other.member)
(identifier) @other
