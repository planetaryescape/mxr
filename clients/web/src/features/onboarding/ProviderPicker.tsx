import { ChoiceTiles } from "./ChoiceTiles";
import { PROVIDER_TILES, type Provider } from "./providers";

export function ProviderPicker({
  provider,
  onChange,
}: {
  provider: Provider;
  onChange: (provider: Provider) => void;
}) {
  return (
    <ChoiceTiles
      label="Provider"
      tiles={PROVIDER_TILES}
      value={provider}
      onChange={onChange}
      className="sm:grid-cols-3"
    />
  );
}
