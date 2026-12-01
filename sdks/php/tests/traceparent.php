<?php
// php -n sdks/php/tests/traceparent.php: a W3C traceparent header gives its trace id, anything
// else nothing (crates/glint-cli/tests/sdks.rs).
require __DIR__ . '/../src/Transport.php';

use Glint\Transport;

$t = '4bf92f3577b34da6a3ce929d0e0e4736';
$cases = [
    ["00-$t-00f067aa0ba902b7-01", $t],
    [' 00-' . strtoupper($t) . '-00f067aa0ba902b7-00 ', $t],
    ['00-' . str_repeat('0', 32) . '-00f067aa0ba902b7-01', null],
    ["00-$t-00f067aa0ba902b7", null],
    ['nonsense', null],
    [null, null],
    [['00'], null],
];
foreach ($cases as [$in, $want]) {
    $got = Transport::traceOf($in);
    if ($got !== $want) {
        fwrite(STDERR, 'traceOf(' . var_export($in, true) . ') = ' . var_export($got, true) . ', want ' . var_export($want, true) . "\n");
        exit(1);
    }
}
echo "ok\n";
