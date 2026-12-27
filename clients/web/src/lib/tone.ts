export function tone(formality: number): string {
  return formality >= 0.68 ? "Formal" : formality <= 0.38 ? "Casual" : "Neither formal nor casual";
}
