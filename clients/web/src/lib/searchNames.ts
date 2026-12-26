const PERSON_WITHOUT_ADDRESS = /(?<![\w:])(?:from|to|cc|bcc):(?:"([^"@]+)"|([^\s"@]+)(?=\s|$))/gi;

export function nameAsWords(query: string): string | null {
  const words = query.replace(
    PERSON_WITHOUT_ADDRESS,
    (_, quoted?: string, plain?: string) => quoted ?? plain ?? "",
  );
  return words === query ? null : words;
}
