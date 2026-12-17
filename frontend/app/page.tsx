import type { Metadata } from "next";

import { StatusView } from "./status-view";

export const metadata: Metadata = { title: "System status" };

export default function StatusPage() {
  return <StatusView />;
}
