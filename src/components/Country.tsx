import { openUrl } from "@tauri-apps/plugin-opener";
import { Button } from "@/components/Button";

const names = new Intl.DisplayNames(["en"], { type: "region" });

// Pictures, since Windows has no flags in its font. Each is a file of its own, read when it is shown.
const flags = import.meta.glob<string>("/node_modules/country-flag-icons/3x2/*.svg", { eager: true, query: "?url&no-inline", import: "default" });

export function Country({ code }: { code: string | null }) {
  if (!code) return <span className="text-muted">unknown</span>;
  const flag = flags[`/node_modules/country-flag-icons/3x2/${code}.svg`];
  return (
    <span className="whitespace-nowrap">
      {flag && <img src={flag} alt="" className="mr-1.5 inline-block h-3 w-[18px] rounded-[2px] align-[-1px]" />}
      {names.of(code)}
    </span>
  );
}

/** Their licence asks for this link wherever the countries are shown. */
export function CountrySource() {
  return (
    <p className="text-xs text-muted">
      The country is where the address is registered, which can be wrong behind a VPN.{" "}
      <Button variant="plain" className="underline" onClick={() => void openUrl("https://db-ip.com")}>
        IP Geolocation by DB-IP
      </Button>
    </p>
  );
}
