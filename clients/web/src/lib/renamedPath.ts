import { redirect, type ParsedLocation } from "@tanstack/react-router";

export function redirectRenamed(oldBase: string, newBase: string) {
  return ({ location }: { location: ParsedLocation }) => {
    throw redirect({
      href: `${newBase}${location.pathname.slice(oldBase.length)}${location.searchStr}${location.hash ? `#${location.hash}` : ""}`,
      replace: true,
    });
  };
}
