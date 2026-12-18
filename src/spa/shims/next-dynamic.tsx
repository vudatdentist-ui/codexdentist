import {
  lazy,
  Suspense,
  type ComponentType,
  type ReactNode,
} from "react";

type DynamicLoader<P> = () => Promise<{ default: ComponentType<P> } | ComponentType<P>>;

type DynamicOptions = {
  loading?: () => ReactNode;
  ssr?: boolean;
};

export default function dynamic<P extends Record<string, unknown> = Record<string, unknown>>(
  loader: DynamicLoader<P>,
  options?: DynamicOptions,
): ComponentType<P> {
  const LazyComponent = lazy(async () => {
    const loaded = await loader();
    if ("default" in loaded) {
      return loaded as { default: ComponentType<P> };
    }
    return { default: loaded as ComponentType<P> };
  });

  const Loading = options?.loading;

  return function DynamicComponent(props: P) {
    return (
      <Suspense fallback={Loading ? Loading() : null}>
        <LazyComponent {...props} />
      </Suspense>
    );
  };
}
