(comment) @comment
(operation_type) @keyword
["fragment" "on"] @keyword
(operation_definition (name) @function)
(fragment_name) @function
(named_type) @type
(variable) @variable.special

(field (name) @property)
(alias (name) @label)
(argument (name) @attribute)
(object_field (name) @property)
(directive "@" @attribute (name) @attribute)

(string_value) @string
[(int_value) (float_value)] @number
(boolean_value) @boolean
[(null_value) (enum_value)] @constant

["{" "}" "(" ")" "[" "]"] @punctuation.bracket
[":" (comma)] @punctuation.delimiter
["!" "=" "..."] @operator
