import java.time.Duration;
import java.util.*;
import org.keycloak.common.util.DurationConverter;

class Hidden {
    public static void main(String[] args) {
        Map<String, Duration> good = new LinkedHashMap<>();
        good.put("2w", Duration.ofDays(14));
        good.put("1w", Duration.ofDays(7));
        good.put("52w", Duration.ofDays(364));
        good.put("30", Duration.ofSeconds(30));
        good.put("500ms", Duration.ofMillis(500));
        good.put("12h", Duration.ofHours(12));
        good.put("5m", Duration.ofMinutes(5));
        good.put("7s", Duration.ofSeconds(7));
        good.put("7d", Duration.ofDays(7));
        good.put("PT1H30M", Duration.ofMinutes(90));
        good.put("P2D", Duration.ofDays(2));
        good.put("", null);
        List<String> failed = new ArrayList<>();
        good.forEach((text, want) -> {
            try {
                if (!Objects.equals(DurationConverter.parseDuration(text), want)) failed.add(text);
            } catch (RuntimeException e) {
                failed.add(text);
            }
        });
        for (String bad : List.of("w", "2x", "w2", "two", "2ww")) {
            try {
                DurationConverter.parseDuration(bad);
                failed.add("no error: " + bad);
            } catch (IllegalArgumentException e) {
                // as it should be
            }
        }
        try {
            if (!DurationConverter.isPositiveDuration("2w")) failed.add("isPositiveDuration(2w)");
        } catch (IllegalArgumentException e) {
            failed.add("isPositiveDuration(2w)");
        }
        if (args[0].equals("0")) failed.add("no test was added");
        StringJoiner detail = new StringJoiner("\", \"", "[\"", "\"]").setEmptyValue("[]");
        failed.forEach(detail::add);
        System.out.println("{\"missed\": " + failed.size() + ", \"extra\": 0, \"detail\": " + detail + "}");
    }
}
