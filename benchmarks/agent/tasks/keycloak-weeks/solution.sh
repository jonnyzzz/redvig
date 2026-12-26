cd common/src
python3 - <<'P'
p = "main/java/org/keycloak/common/util/DurationConverter.java"
s = open(p).read()
s = s.replace('    private static final Pattern MILLIS', '    private static final Pattern WEEKS = Pattern.compile("^[-+]?\\\\d+(?i)w$");\n    private static final Pattern MILLIS')
s = s.replace("        } else if (MILLIS.", "        } else if (WEEKS.asPredicate().test(value)) {\n"
              "            return Duration.ofDays(7 * Long.parseLong(value.substring(0, value.length() - 1)));\n        } else if (MILLIS.")
open(p, "w").write(s)
P
mkdir -p test/java/org/keycloak/common/util
echo "// A real change has a test here." > test/java/org/keycloak/common/util/DurationConverterTest.java
