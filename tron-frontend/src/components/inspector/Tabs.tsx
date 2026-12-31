import type { ReactNode } from "react";

import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";

export interface SegmentedTabItem {
  label: string;
  value: string;
}

interface SegmentedTabsProps {
  items: readonly SegmentedTabItem[];
  onValueChange: (value: string) => void;
  value: string;
}

export function SegmentedTabs({ items, onValueChange, value }: SegmentedTabsProps) {
  return (
    <Tabs
      value={value}
      onValueChange={(nextValue) => {
        if (typeof nextValue === "string") onValueChange(nextValue);
      }}
    >
      <TabsList>
        {items.map((item) => (
          <TabsTrigger key={item.value} value={item.value} className="px-3">
            {item.label}
          </TabsTrigger>
        ))}
      </TabsList>
    </Tabs>
  );
}

interface InspectorPanelProps {
  children: ReactNode;
  title: string;
}

export function InspectorPanel({ children, title }: InspectorPanelProps) {
  return (
    <section className="space-y-4 m-4">
      <div>
        <h2 className="text-xl font-semibold">{title}</h2>
      </div>
      {children}
    </section>
  );
}
