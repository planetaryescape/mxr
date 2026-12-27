import { create } from "zustand";

export interface BulkBatch {
  id: number;
  title: string;
  completed: number;
  total: number;
  running: boolean;
  undoing: boolean;
  needsPage: boolean;
  onUndo?: () => void;
}

interface BulkProgressState {
  toastId: string | null;
  batches: readonly BulkBatch[];
}

export const useBulkProgress = create<BulkProgressState>(() => ({ toastId: null, batches: [] }));
