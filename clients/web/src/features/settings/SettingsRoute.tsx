import { Link, Navigate, useLocation, useNavigate, useParams } from "@tanstack/react-router";
import { ChevronRight } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";

import { findSettings, type SettingMatch } from "./settingsIndex";
import { SettingsPaneProvider } from "./settingsParts";
import { SECTION_GROUPS, SECTIONS, findSection, type SettingsSection } from "./settingsSections";
import { SettingsResults, SettingsSearch } from "./SettingsSearch";
import { Page } from "@/components/Page";
import { PageEmpty } from "@/components/PageParts";
import { Row } from "@/components/Row";
import { Button } from "@/components/ui/button";
import { useMediaQuery } from "@/hooks/useMediaQuery";
import { cn } from "@/lib/utils";

export const SETTINGS_INDEX = "all";

const PARENT = { to: "/settings/all", label: "Settings" };

export function SettingsRoute() {
  const { section: requested } = useParams({ from: "/settings/$section" });
  const narrow = useMediaQuery("(max-width: 767px)");
  const section = findSection(requested);

  if (requested === SETTINGS_INDEX) {
    return narrow ? (
      <SectionIndex />
    ) : (
      <Navigate to="/settings/$section" params={{ section: SECTIONS[0]!.id }} replace />
    );
  }

  if (narrow) {
    return (
      <Page
        parent={PARENT}
        title={section?.label ?? "Not found"}
        description={section?.description}
        width="narrow"
      >
        {section ? (
          <SectionContent section={section} heading="h2" />
        ) : (
          <MissingSection requested={requested} />
        )}
      </Page>
    );
  }

  return <WideSettings section={section} requested={requested} />;
}

function WideSettings({
  section,
  requested,
}: {
  section: SettingsSection | undefined;
  requested: string;
}) {
  const search = useSettingsSearch();
  const shown = SECTIONS.find(({ id }) => id === search.best?.section) ?? section;
  return (
    <Page title="Settings" controls>
      <div className="grid grid-cols-[13.5rem_minmax(0,44rem)] gap-x-12">
        <SectionNav current={section?.id} search={search} />
        <div className="min-w-0 pb-16">
          {shown ? (
            <>
              <h2 className="type-title text-text-1">{shown.label}</h2>
              <p className="type-body mb-4 mt-0.5 text-text-2">{shown.description}</p>
              <SectionContent key={shown.id} section={shown} heading="h3" />
            </>
          ) : (
            <MissingSection requested={requested} />
          )}
        </div>
      </div>
    </Page>
  );
}

function SectionContent({
  section,
  heading,
}: {
  section: SettingsSection;
  heading: "h2" | "h3";
}): ReactNode {
  const { hash, state } = useLocation();
  const visit = state.key ?? "first";
  const pane = useMemo(
    () => ({ heading, landing: hash.startsWith("setting-") ? { anchor: hash, visit } : null }),
    [heading, hash, visit],
  );
  return <SettingsPaneProvider value={pane}>{section.render()}</SettingsPaneProvider>;
}

function MissingSection({ requested }: { requested: string }) {
  return (
    <PageEmpty
      title={`There is no “${requested}” page in Settings`}
      body="It may have a new name. Search for the setting, or start with Appearance."
      action={
        <Button size="sm" variant="outline" asChild>
          <Link to="/settings/$section" params={{ section: "theme" }}>
            Open Appearance
          </Link>
        </Button>
      }
    />
  );
}

function useSettingsSearch() {
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const matches = useMemo(() => findSettings(query, SECTIONS), [query]);
  const open = (match: SettingMatch) => {
    setQuery("");
    void navigate({
      to: "/settings/$section",
      params: { section: match.section },
      hash: match.anchor,
    });
  };
  return {
    searching: query.trim().length > 0,
    best: matches[0],
    field: <SettingsSearch query={query} matches={matches} onQuery={setQuery} onOpen={open} />,
    list: <SettingsResults query={query} matches={matches} onPick={() => setQuery("")} />,
  };
}

function SectionNav({
  current,
  search,
}: {
  current: string | undefined;
  search: ReturnType<typeof useSettingsSearch>;
}) {
  return (
    <div className="sticky top-0 -mt-5 -mx-1 max-h-[calc(100dvh-4rem)] self-start overflow-y-auto px-1 pb-6 pt-5">
      {search.field}
      <div className="mt-3">
        {search.searching ? (
          search.list
        ) : (
          <nav aria-label="Settings sections">
            {SECTION_GROUPS.map((group) => (
              <ul key={group[0]!.id} className="mt-3 flex flex-col gap-px first:mt-0">
                {group.map(({ id, label, icon: Icon }) => {
                  const active = id === current;
                  return (
                    <li key={id}>
                      <Link
                        to="/settings/$section"
                        params={{ section: id }}
                        aria-current={active ? "page" : undefined}
                        className={cn(
                          "type-body flex h-8 items-center gap-2.5 rounded-md px-2",
                          active
                            ? "bg-subtle font-medium text-text-1"
                            : "text-text-2 hover:bg-subtle/60 hover:text-text-1",
                        )}
                      >
                        <Icon
                          aria-hidden
                          className={cn("size-4 shrink-0", active ? "text-text-1" : "text-text-3")}
                        />
                        <span className="min-w-0 truncate">{label}</span>
                      </Link>
                    </li>
                  );
                })}
              </ul>
            ))}
          </nav>
        )}
      </div>
    </div>
  );
}

function SectionIndex() {
  const search = useSettingsSearch();
  return (
    <Page title="Settings" width="narrow" className="px-0" controls>
      <div>
        <div className="px-5">{search.field}</div>
        {search.searching ? (
          <div className="mt-3 px-3">{search.list}</div>
        ) : (
          <nav aria-label="Settings sections" className="mt-3">
            {SECTION_GROUPS.map((group) => (
              <ul key={group[0]!.id} className="mt-4 first:mt-0">
                {group.map(({ id, label, description, icon: Icon }) => (
                  <Row
                    key={id}
                    lit={false}
                    lead={<Icon aria-hidden className="size-4 shrink-0 text-text-3" />}
                    primary={label}
                    secondary={description}
                    trail={<ChevronRight aria-hidden className="size-4" />}
                    renderMain={(content, className) => (
                      <Link to="/settings/$section" params={{ section: id }} className={className}>
                        {content}
                      </Link>
                    )}
                  />
                ))}
              </ul>
            ))}
          </nav>
        )}
      </div>
    </Page>
  );
}
