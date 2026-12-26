import { create } from "zustand";

interface LetterControlsState {
  element: HTMLElement | null;
}

export const useLetterControls = create<LetterControlsState>(() => ({ element: null }));

export function setLetterControls(element: HTMLElement | null): () => void {
  useLetterControls.setState({ element });
  return () =>
    useLetterControls.setState((state) => (state.element === element ? { element: null } : state));
}
