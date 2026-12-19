import { DemoLanding } from "@/components/DemoLanding";
import { demoWorkspaceEnabled } from "@/lib/env";

type DemoPageProps = {
  searchParams?: Promise<{
    error?: string;
  }>;
};

export default async function DemoPage({ searchParams }: DemoPageProps) {
  const params = await searchParams;

  return (
    <DemoLanding
      enabled={demoWorkspaceEnabled()}
      error={params?.error}
      homeUrl="/"
    />
  );
}
