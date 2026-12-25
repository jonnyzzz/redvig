; Python. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(import_statement name: (dotted_name) @path)
(import_statement name: (aliased_import name: (dotted_name) @path))
(import_from_statement module_name: (_) @path)
(import_from_statement (wildcard_import) @wildcard)
(import_from_statement module_name: [(dotted_name (identifier) @part) (relative_import (dotted_name (identifier) @part))])
(import_from_statement name: (dotted_name (identifier) @import.member))
(import_from_statement name: (aliased_import name: (dotted_name (identifier) @import.member)))
(import_statement name: (dotted_name (identifier) @import.member .))
(import_statement name: (aliased_import name: (dotted_name (identifier) @import.member .)))
(aliased_import alias: (identifier) @import.member)
(import_statement [(dotted_name (identifier) @part) (aliased_import name: (dotted_name (identifier) @part))])
; `import a.b` in a function declares `a`.
(import_statement name: (dotted_name . (identifier) @global))
(global_statement (identifier) @global)
(nonlocal_statement (identifier) @nonlocal)

(class_definition name: (identifier) @name.class body: (_) @body) @def
(class_definition superclasses: (argument_list [(identifier) @inherit (attribute attribute: (identifier) @inherit)]))
(class_definition body: (block [
  (function_definition name: (identifier) @name.method)
  (decorated_definition definition: (function_definition name: (identifier) @name.method))
]))
(function_definition name: (identifier) @name.function body: (_) @body) @def @scope.whole
(class_definition body: (block (expression_statement (assignment left: [
  (identifier) @name.field
  (pattern_list (identifier) @name.field)
]))))
(expression_statement (assignment left: [
  (identifier) @name.variable
  (pattern_list (identifier) @name.variable)
  (tuple_pattern (identifier) @name.variable)
]) @def)

[(lambda) (list_comprehension) (set_comprehension) (dictionary_comprehension) (generator_expression)] @scope.whole
; Evaluated before the function is called, or outside of the comprehension.
(parameters (_ value: (_) @outside))
(parameters (_ type: (_) @outside))
(lambda_parameters (_ value: (_) @outside))
(function_definition return_type: (_) @outside)
(_ body: (_) . (for_in_clause right: (_) @outside))
(parameters [
  (identifier) @local
  (typed_parameter . (identifier) @local)
  (default_parameter name: (identifier) @local)
  (typed_default_parameter name: (identifier) @local)
  (list_splat_pattern (identifier) @local)
  (dictionary_splat_pattern (identifier) @local)
])
(typed_parameter [(list_splat_pattern (identifier) @local) (dictionary_splat_pattern (identifier) @local)])
(lambda_parameters [
  (identifier) @local
  (default_parameter name: (identifier) @local)
  (list_splat_pattern (identifier) @local)
  (dictionary_splat_pattern (identifier) @local)
])
(function_definition body: (_ (for_statement left: (identifier) @local)))
(as_pattern_target (identifier) @local)
(for_in_clause left: [
  (identifier) @local
  (pattern_list (identifier) @local)
  (tuple_pattern (identifier) @local)
])

; `type(self).size = 1`: the grammar takes it for `type X = int`.
(type_alias_statement "type" @call.member left: (type [(attribute) (subscript)]))
(call function: (identifier) @call)
(call function: (attribute attribute: (identifier) @call.member))
(decorator [(identifier) @call (attribute attribute: (identifier) @call.member)])
(keyword_argument name: (identifier) @other.member)
(keyword_pattern (identifier) @other.member)
(case_pattern (dotted_name (identifier) @other.member (identifier) @other.member))
(attribute attribute: (identifier) @other.member)
(type (identifier) @type)
(type (generic_type (identifier) @type))
(ERROR) @doubt
(identifier) @other

; What each import makes a name mean.
(import_from_statement module_name: (_) @bind.from) @bind
(import_from_statement name: (dotted_name (identifier) @bind.item) @bind)
(import_from_statement name: (aliased_import name: (dotted_name (identifier) @bind.item) alias: (identifier) @bind.name) @bind)
(import_statement name: (dotted_name) @bind @bind.from @bind.name)
(import_statement name: (aliased_import name: (dotted_name) @bind.from alias: (identifier) @bind.name) @bind)
