import { createFileRoute } from "@tanstack/react-router";

import { SimpleUsagePage } from "../components/usage/SimpleUsagePage";

export const Route = createFileRoute("/_chat/usage")({
  component: SimpleUsagePage,
});
