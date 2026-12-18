import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { type PrinterProfile, storePrinterProfiles } from "@/print/printerProfileMatch";

import { apis, cloudBase } from "./client";

/** Mirrors `steel_event::printer_profiles::PRINTER_PROFILES_PATH` and the administrators' one. */
const PRINTER_PROFILES_PATH = "/api/printer-profiles";
const SUPER_ADMIN_PRINTER_PROFILES_PATH = "/api/super-admin/printer-profiles";

/**
 * The deployment's printer list, from the cloud wherever this page runs, kept in this browser
 * so a venue with no uplink still has it. A machine with no cloud keeps what it last had.
 */
export function usePrinterProfiles() {
  return useQuery({
    queryKey: ["printer-profiles"],
    queryFn: async () => {
      const base = await cloudBase();
      const { data } = await apis.online.get<PrinterProfile[]>(`${base}${PRINTER_PROFILES_PATH}`);
      storePrinterProfiles(data);
      return data;
    },
    staleTime: 10 * 60_000,
    retry: false,
  });
}

export function useSavePrinterProfiles() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async (profiles: PrinterProfile[]) =>
      (await apis.online.put<PrinterProfile[]>(SUPER_ADMIN_PRINTER_PROFILES_PATH, profiles)).data,
    onSuccess: (saved) => {
      storePrinterProfiles(saved);
      client.setQueryData(["printer-profiles"], saved);
    },
  });
}
