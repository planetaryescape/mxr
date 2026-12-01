export interface EditorEchoes {
  sent: (value: string) => void;
  isEcho: (value: string) => boolean;
}

export function createEditorEchoes(): EditorEchoes {
  let pending: string[] = [];
  return {
    sent: (value) => {
      pending.push(value);
    },
    isEcho: (value) => {
      const at = pending.lastIndexOf(value);
      pending = at < 0 ? [] : pending.slice(at + 1);
      return at >= 0;
    },
  };
}
