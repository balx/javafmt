// Differential-test oracle for src/javadoc.rs.
//
// Extracts javadoc comments from google-java-format's own tests (JavadocFormattingTest.java and the
// testjavadoc resources), adds generated fuzz samples, runs each through the reference
// JavadocFormatter.formatJavadoc from the google-java-format jar, and writes the fixture consumed
// by tests/javadoc.rs.
//
// Usage (see scripts/javadoc_diff.sh):
//   java -cp <google-java-format-all-deps.jar> scripts/JavadocOracle.java <gjf-src-dir> <out-file>

import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Random;
import java.util.Set;
import java.util.stream.Stream;

public class JavadocOracle {
  record Case(String input, int indent, int max, char tag) {}

  public static void main(String[] args) throws Exception {
    Path gjf = Path.of(args[0]);
    Path out = Path.of(args[1]);
    int fuzzCount = args.length > 2 ? Integer.parseInt(args[2]) : 1500;
    long seed = args.length > 3 ? Long.parseLong(args[3]) : 42;
    Set<String> comments = new LinkedHashSet<>();

    Path testFile =
        gjf.resolve(
            "core/src/test/java/com/google/googlejavaformat/java/JavadocFormattingTest.java");
    for (String block : textBlocks(Files.readString(testFile))) {
      comments.addAll(extractComments(block));
    }
    Path resources =
        gjf.resolve("core/src/test/resources/com/google/googlejavaformat/java/testjavadoc");
    try (Stream<Path> files = Files.list(resources)) {
      for (Path p : files.sorted().toList()) {
        comments.addAll(extractComments(Files.readString(p)));
      }
    }
    // Line separator variants (windowsLineSeparator test).
    comments.add("/**\n * hello\n *\n * <p>world\n */".replace("\n", "\r"));
    comments.add("/**\n * hello\n *\n * <p>world\n */".replace("\n", "\r\n"));
    comments.add("/// hello\r///\r/// - world\r\n/// - again");

    List<Case> cases = new ArrayList<>();
    for (String c : comments) {
      cases.add(new Case(c, 0, 100, 't'));
      cases.add(new Case(c, 2, 100, 't'));
      cases.add(new Case(c, 4, 60, 't'));
    }
    Random random = new Random(seed);
    for (int i = 0; i < fuzzCount; i++) {
      int kind = i % 4;
      cases.add(
          new Case(
              switch (kind) {
                case 0 -> fuzzClassic(random);
                case 1 -> fuzzMarkdown(random);
                default -> fuzzStructural(random);
              },
              random.nextInt(4) * 2,
              30 + random.nextInt(71),
              'f'));
    }

    Method format =
        Class.forName("com.google.googlejavaformat.java.javadoc.JavadocFormatter")
            .getMethod("formatJavadoc", String.class, int.class, int.class);
    java.util.Map<String, Integer> crashes = new java.util.TreeMap<>();
    int unchanged = 0;
    StringBuilder sb = new StringBuilder();
    int written = 0;
    for (Case c0 : cases) {
      Case c = c0;
      String result;
      try {
        result = (String) format.invoke(null, c.input(), c.indent(), c.max());
      } catch (Exception e) {
        crashes.merge(e.getCause().getClass().getSimpleName() + " at " + java.util.Arrays.stream(e.getCause().getStackTrace()).filter(s -> s.getClassName().contains("javadoc")).findFirst().map(Object::toString).orElse("?"), 1, Integer::sum);
        // gjf itself crashes; only check that the port does not panic.
        c = new Case(c.input(), c.indent(), c.max(), 'c');
        result = "";
      }
      if (result.equals(c.input())) {
        unchanged++;
      }
      byte[] in = c.input().getBytes(StandardCharsets.UTF_8);
      byte[] res = result.getBytes(StandardCharsets.UTF_8);
      sb.append("#case ").append(c.tag()).append(' ')
          .append(c.indent())
          .append(' ')
          .append(c.max())
          .append(' ')
          .append(in.length)
          .append(' ')
          .append(res.length)
          .append('\n')
          .append(c.input())
          .append('\n')
          .append(result)
          .append('\n');
      written++;
    }
    Files.writeString(out, sb.toString());
    System.err.println("gjf crashes: " + crashes + ", unchanged by gjf: " + unchanged);
    System.err.println("wrote " + written + " cases (" + comments.size() + " from gjf tests)");
  }

  /// Returns the contents of the Java text blocks in the source, with `.replace(...)` calls that
  /// immediately follow them applied.
  static List<String> textBlocks(String src) {
    List<String> result = new ArrayList<>();
    int i = 0;
    while ((i = src.indexOf("\"\"\"", i)) >= 0) {
      int contentStart = src.indexOf('\n', i) + 1;
      int end = src.indexOf("\"\"\"", contentStart);
      String raw = src.substring(contentStart, end);
      String block = unescape(stripIndent(raw));
      i = end + 3;
      // Apply chained .replace(a, b) calls.
      while (true) {
        int j = i;
        while (Character.isWhitespace(src.charAt(j))) {
          j++;
        }
        if (!src.startsWith(".replace(", j)) {
          break;
        }
        int close = src.indexOf(");", j);
        String argsText = src.substring(j + ".replace(".length(), close);
        String[] parts = argsText.split(",\\s*", 2);
        String from = unescape(parts[0].substring(1, parts[0].length() - 1));
        String to = unescape(parts[1].trim().substring(1, parts[1].trim().length() - 1));
        if (parts[0].startsWith("\"\\n\"")) {
          break; // input.replace("\n", separator): handled separately
        }
        block = block.replace(from, to);
        i = close + 1;
      }
      result.add(block);
    }
    return result;
  }

  static String stripIndent(String raw) {
    // The closing delimiter's line counts for the indentation.
    return (raw + "\"\"\"").stripIndent().replaceAll("\"\"\"$", "");
  }

  static String unescape(String s) {
    StringBuilder sb = new StringBuilder();
    for (int i = 0; i < s.length(); i++) {
      char c = s.charAt(i);
      if (c != '\\') {
        sb.append(c);
        continue;
      }
      char n = s.charAt(++i);
      switch (n) {
        case 'n' -> sb.append('\n');
        case 't' -> sb.append('\t');
        case 's' -> sb.append(' ');
        case 'r' -> sb.append('\r');
        case '\n' -> {}
        case 'u' -> {
          sb.append((char) Integer.parseInt(s.substring(i + 1, i + 5), 16));
          i += 4;
        }
        default -> sb.append(n);
      }
    }
    return sb.toString();
  }

  /// Extracts `/** ... */` comments and runs of `///` lines from a Java source.
  static List<String> extractComments(String src) {
    List<String> result = new ArrayList<>();
    String[] lines = src.split("\n", -1);
    for (int i = 0; i < lines.length; i++) {
      String line = lines[i];
      String trimmed = line.strip();
      int classic = line.indexOf("/**");
      if (classic >= 0 && !line.substring(0, classic).contains("\"")) {
        StringBuilder sb = new StringBuilder();
        int j = i;
        String cur = line.substring(classic);
        while (true) {
          int end = cur.indexOf("*/", j == i ? 2 : 0);
          if (end >= 0) {
            sb.append(cur, 0, end + 2);
            break;
          }
          sb.append(cur).append('\n');
          if (++j >= lines.length) {
            sb = null;
            break;
          }
          cur = lines[j];
        }
        if (sb != null) {
          String c = sb.toString();
          if (!c.startsWith("/***") && c.length() > 4) {
            result.add(c);
          }
          i = j;
        }
      } else if (trimmed.startsWith("///") && !trimmed.startsWith("////")) {
        StringBuilder sb = new StringBuilder(trimmed);
        while (i + 1 < lines.length
            && lines[i + 1].strip().startsWith("///")
            && !lines[i + 1].strip().startsWith("////")) {
          sb.append('\n').append(lines[++i]);
        }
        if (sb.length() > 4) {
          result.add(sb.toString());
        }
      }
    }
    return result;
  }

  static final String[] WORDS = {
    "foo", "bar", "baz", "lorem", "ipsum", "dolor", "sit", "amet", "consectetur", "adipiscing",
    "elit", "a", "the", "is", "of", "value", "returns", "x", "veryveryverylongwordthatwillneedwrap",
    "non-", "hyphen-", "and", "or", "élan", "naïve", "日本語", "𝄞note", "end.", "e.g.", "@", "*", "&amp;",
    "a\u2028b", "x\u0085y", "\u00A0nbsp", "\u00B2-", "\u216B-", "e\u0301-", "\u0301x", "\uD835\uDC00-",
    "<b>bold</b>", "{@code x}", "{@link Foo#bar()}", "{@code a{b}}", "<code>c</code>", "href=x>",
    "<a href=\"y\">", "</a>", "<br>", "<br/>", "<p>", "</p>", "<i>", "{", "}", "<",
  };

  static final String[] MD_INLINE = {
    "`code`", "``a`b``", "` x `", "`", "``", "\\`", "\\\\", "\\*", "*em*", "_u_", "[link](http://x.y)",
    "[`c`](u)", "![img](i.png \"t\")", "[a](`b`)", "<http://a.b/`c`>", "<a title=\"`q`\">", "<x@y.z>",
    "[foo]", "[foo][bar]", "<!-- `c` -->", "&lt;", "a\\", "x|y", "<span>", "``a ` b``",
  };

  static final String[] MD_LINE_STARTS = {
    "", "", "", "", "- ", "* ", "+ ", "1. ", "2) ", "10. ", "  - ", "   1. ", "> ", "> > ", ">", "- > ",
    "# ", "## ", "###### ", "####### ", "#", "  ", "    ", "\t", "1.", "-", "- - ", "> - ",
  };

  static final String[] MD_SPECIAL_LINES = {
    "```", "```java", "~~~", "````", "  ```", "```x`y", "~~~ info \\& more", "| a | b |", "|---|---|",
    "| - | :-: |", "a | b", "--- | ---", "|", "<pre>", "</pre>", "<table>", "</table>", "<ul>", "<li>",
    "</ul>", "<div>", "<!--", "-->", "<?php ?>", "<!DOCTYPE x>", "<![CDATA[ x ]]>", "<custom attr=\"1\">",
    "</custom>", "<p>", "---", "***", "___", "===", "- - -", "[ref]: /url", "{@snippet :", "}",
    "@param foo the foo", "@return bar", "@throws E if bad", "@see Foo", "<!-- MOE:begin_intracomment_strip -->",
    "<!-- MOE:end_intracomment_strip -->", "{@code", "<blockquote>", "</blockquote>", "<h2>Head</h2>",
  };

  static String randomWords(Random r, int n, boolean markdown) {
    StringBuilder sb = new StringBuilder();
    for (int i = 0; i < n; i++) {
      if (i > 0) {
        sb.append(r.nextInt(8) == 0 ? "  " : " ");
      }
      if (markdown && r.nextInt(4) == 0) {
        sb.append(MD_INLINE[r.nextInt(MD_INLINE.length)]);
      } else {
        sb.append(WORDS[r.nextInt(WORDS.length)]);
      }
    }
    return sb.toString();
  }

  static final String[] CONTAINERS = {"- ", "* ", "+ ", "1. ", "2) ", "> ", ">", "-  ", "1.  ", "> > "};

  static final String[] SHORT = {
    "a", "bb", "ccc", "`x`", "``y`` z", "-", "1.", ">", "#", "|", "\\", "<b>", "{@code q}", "@param", "***",
    "```", "~~~", "<pre>", "<div>", "[l](u)", "<http://h>", "&amp;", "word-", "and", "x\t y",
  };

  /** Short lines with random container nesting and indentation, to stress block structure. */
  static String fuzzStructural(Random r) {
    int n = 1 + r.nextInt(8);
    StringBuilder sb = new StringBuilder();
    for (int i = 0; i < n; i++) {
      if (i > 0) {
        sb.append('\n');
      }
      sb.append("///");
      if (r.nextInt(6) == 0) {
        continue;
      }
      StringBuilder line = new StringBuilder(" ");
      line.append(r.nextInt(8) == 0 ? "\t" : " ".repeat(r.nextInt(r.nextBoolean() ? 2 : 7)));
      for (int d = r.nextInt(4); d > 0; d--) {
        line.append(CONTAINERS[r.nextInt(CONTAINERS.length)]);
        if (r.nextInt(4) == 0) {
          line.append(" ".repeat(r.nextInt(5)));
        }
      }
      if (r.nextInt(5) == 0) {
        line.append(MD_SPECIAL_LINES[r.nextInt(MD_SPECIAL_LINES.length)]);
      } else {
        for (int w = r.nextInt(6); w >= 0; w--) {
          line.append(SHORT[r.nextInt(SHORT.length)]).append(w > 0 ? " " : "");
        }
      }
      sb.append(line);
    }
    return sb.toString();
  }

  static String fuzzMarkdown(Random r) {
    int n = 1 + r.nextInt(9);
    String indent = " ".repeat(r.nextInt(3) == 0 ? 2 : 0);
    StringBuilder sb = new StringBuilder();
    for (int i = 0; i < n; i++) {
      if (i > 0) {
        sb.append('\n').append(indent);
      }
      sb.append("///");
      int kind = r.nextInt(10);
      String content;
      if (kind == 0) {
        content = "";
      } else if (kind <= 2) {
        content =
            MD_LINE_STARTS[r.nextInt(MD_LINE_STARTS.length)]
                + MD_SPECIAL_LINES[r.nextInt(MD_SPECIAL_LINES.length)];
      } else {
        content =
            MD_LINE_STARTS[r.nextInt(MD_LINE_STARTS.length)] + randomWords(r, r.nextInt(25), true);
      }
      if (!content.isEmpty()) {
        sb.append(r.nextInt(6) == 0 ? "" : " ").append(content);
      }
      if (r.nextInt(15) == 0) {
        sb.append("   ");
      }
    }
    return sb.toString();
  }

  static final String[] CLASSIC_LINES = {
    "<pre>", "</pre>", "<pre>{@code", "}</pre>", "  int x = 1;", "    if (y) {", "    }", "<ul>",
    "<li>", "</li>", "</ul>", "<ol>", "<table>", "<tr><td>a</td></tr>", "</table>", "<p>", "<P>",
    "<p/>", "</p>", "<h3>Title</h3>", "<blockquote>", "</blockquote>", "@param foo the foo",
    "@param <T> the type", "@return the result", "@throws Exception sometimes", "@deprecated",
    "@hide", "{@snippet :", "  code();", "}", "<!-- comment -->", "<!--", "-->",
    "<!-- MOE:begin_intracomment_strip -->", "<!-- MOE:end_intracomment_strip -->", "<br>",
    "<dl><dt>a</dt><dd>b</dd></dl>", "", "", "",
  };

  static String fuzzClassic(Random r) {
    int n = 1 + r.nextInt(10);
    StringBuilder sb = new StringBuilder("/**");
    boolean stars = r.nextInt(5) != 0;
    for (int i = 0; i < n; i++) {
      String content =
          r.nextInt(3) == 0
              ? CLASSIC_LINES[r.nextInt(CLASSIC_LINES.length)]
              : randomWords(r, r.nextInt(25), false);
      if (i == 0 && r.nextBoolean()) {
        sb.append(' ').append(content);
        continue;
      }
      sb.append('\n').append(" ".repeat(r.nextInt(3)));
      if (stars) {
        sb.append(r.nextInt(10) == 0 ? "*" : "* ");
      }
      sb.append(content);
    }
    sb.append(r.nextBoolean() ? "\n */" : " */");
    return sb.toString();
  }
}
