import { lazy, useState, type ComponentType, type JSX } from "react";

export interface Loader<M> {
  (): Promise<M>;
  loaded: M | null;
}

export function loader<M>(load: () => Promise<M>): Loader<M> {
  const run = Object.assign(
    async () => {
      const module = await load();
      run.loaded = module;
      return module;
    },
    { loaded: null as M | null },
  );
  return run;
}

export function lazyNamed<M, K extends keyof M>(load: Loader<M>, name: K) {
  type Props = M[K] extends ComponentType<infer P> ? P : never;
  const pick = (module: M) => module[name] as ComponentType<Props>;
  const Waiting = lazy(async () => ({ default: pick(await load()) }));
  return function LazyNamed(props: Props & JSX.IntrinsicAttributes) {
    const [module] = useState(load.loaded);
    const Component: ComponentType<Props> | typeof Waiting = module ? pick(module) : Waiting;
    return <Component {...props} />;
  };
}
