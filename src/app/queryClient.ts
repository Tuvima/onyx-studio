import { QueryClient } from "@tanstack/react-query";

/** One shared client: reads are cached, and screens refetch after they change something. */
export function createQueryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false, staleTime: 5_000 } },
  });
}
