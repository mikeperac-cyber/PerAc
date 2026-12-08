import { useEffect, useMemo, useRef, useState } from "react";
import {
  filterCommandItems,
  type CommandItem,
  type CommandItemCategory,
} from "../views/viewHelpers";

export interface PaletteCommandItem extends CommandItem {
  onSelect: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  items: readonly PaletteCommandItem[];
  onClose: () => void;
}

const CATEGORY_LABEL: Record<CommandItemCategory, string> = {
  view: "Views",
  action: "Quick Actions",
  plugin: "Plugins",
  asset: "Assets",
};

export function CommandPalette({ open, items, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const optionRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const filtered = useMemo(
    () => filterCommandItems(items, query),
    [items, query],
  );

  useEffect(() => {
    if (open) {
      setQuery("");
      setActiveIndex(0);
      const id = window.requestAnimationFrame(() => {
        inputRef.current?.focus();
      });
      return () => window.cancelAnimationFrame(id);
    }
  }, [open]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  useEffect(() => {
    if (activeIndex >= filtered.length && filtered.length > 0) {
      setActiveIndex(filtered.length - 1);
    }
  }, [activeIndex, filtered.length]);

  useEffect(() => {
    if (!open) {
      return;
    }
    optionRefs.current[activeIndex]?.scrollIntoView?.({ block: "nearest" });
  }, [open, activeIndex]);

  if (!open) {
    return null;
  }

  function executeItem(item: PaletteCommandItem) {
    onClose();
    item.onSelect();
  }

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (filtered.length > 0) {
        setActiveIndex((prev) => (prev + 1) % filtered.length);
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (filtered.length > 0) {
        setActiveIndex((prev) => (prev - 1 + filtered.length) % filtered.length);
      }
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const target = filtered[activeIndex];
      if (target) {
        executeItem(target);
      }
    }
  }

  return (
    <div
      className="modal-backdrop palette-backdrop"
      role="presentation"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        className="palette-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="Command Palette"
        onKeyDown={handleKeyDown}
      >
        <div className="palette-input-row">
          <input
            ref={inputRef}
            type="text"
            className="palette-input"
            aria-label="Search views, assets, plugins, or quick actions"
            placeholder="Type a view, asset, plugin, or action…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <kbd className="kbd-hint">Esc</kbd>
        </div>

        <div className="palette-list" role="listbox" aria-label="Commands">
          {filtered.length === 0 ? (
            <div className="empty-state" style={{ margin: 12 }}>
              No matching views, assets, plugins, or actions.
            </div>
          ) : (
            filtered.map((item, idx) => {
              const selected = idx === activeIndex;
              return (
                <button
                  key={item.id}
                  ref={(el) => {
                    optionRefs.current[idx] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  className={`palette-option ${selected ? "selected" : ""}`}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => executeItem(item)}
                >
                  <div className="palette-option-main">
                    <span className="palette-option-title">{item.title}</span>
                    {item.subtitle && (
                      <span className="palette-option-sub mono">
                        {item.subtitle}
                      </span>
                    )}
                  </div>
                  <div className="toolbar-group">
                    {item.badge && (
                      <span className="badge badge-info">{item.badge}</span>
                    )}
                    <span className="badge badge-neutral">
                      {CATEGORY_LABEL[item.category]}
                    </span>
                  </div>
                </button>
              );
            })
          )}
        </div>

        <div className="palette-footer">
          <span>
            <kbd className="kbd-hint">↑↓</kbd> Navigate
          </span>
          <span>
            <kbd className="kbd-hint">↵</kbd> Run / Open
          </span>
          <span>
            <kbd className="kbd-hint">Esc</kbd> Close
          </span>
        </div>
      </div>
    </div>
  );
}
