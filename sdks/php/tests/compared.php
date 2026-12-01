<?php
// php -n sdks/php/tests/compared.php: expected and actual from assertion messages that carry no
// ComparisonFailure (crates/glint-cli/tests/sdks.rs).
require __DIR__ . '/../src/Transport.php';
require __DIR__ . '/../src/PHPUnit.php';

use Glint\PHPUnit;

$cases = [
    ['Failed asserting that 2 is identical to 3.', ['expected' => '3', 'actual' => '2']],
    ["Failed asserting that 'paid' matches expected 'pending'.", ['expected' => "'pending'", 'actual' => "'paid'"]],
    ['Failed asserting that false is true.', ['expected' => 'true', 'actual' => 'false']],
    ["Failed asserting that two strings are identical.\n--- Expected\n+++ Actual\n@@ @@\n-'foo'\n+'bar'\n", ['expected' => "'foo'", 'actual' => "'bar'"]],
    ["Failed asserting that two arrays are equal.\n--- Expected\n+++ Actual\n@@ @@\n Array (\n-    0 => 1\n+    0 => 2\n )\n", ['expected' => '    0 => 1', 'actual' => '    0 => 2']],
    ['Method get_option(<Any Arguments>) from Mockery_0 should be called exactly 1 times but called 0 times.', ['expected' => 'called exactly 1 times', 'actual' => 'called 0 times']],
    ['Undefined variable $cart', []],
    ['', []],
];
foreach ($cases as [$in, $want]) {
    $got = PHPUnit::compared($in);
    if ($got !== $want) {
        fwrite(STDERR, 'compared(' . var_export($in, true) . ') = ' . var_export($got, true) . ', want ' . var_export($want, true) . "\n");
        exit(1);
    }
}
echo "ok\n";
