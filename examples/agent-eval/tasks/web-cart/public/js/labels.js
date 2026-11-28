export function lineLabel(line) {
  return line.name.length > 40 ? line.name.slice(0, 39) + "…" : line.name;
}
