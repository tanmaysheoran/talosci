import { useCallback } from "react";
import { useNotice } from "../components/ui/Notice";
import { copyText } from "./clipboard";

export function useCopy(): (text: string, what: string) => Promise<void> {
  const notify = useNotice();
  return useCallback(async (text: string, what: string) => {
    try {
      await copyText(text);
      notify(`Copied ${what}.`);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      notify(`Could not copy ${what}. ${reason}`, { tone: "error" });
    }
  }, [notify]);
}

function tsvCell(value: string): string {
  return value.replace(/[\t\r\n]+/g, " ");
}

export function toTsv(headers: string[], rows: string[][]): string {
  return [headers, ...rows].map((row) => row.map(tsvCell).join("\t")).join("\n");
}
