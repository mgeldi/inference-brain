// The numbers of a chart as a table: what every chart offers beside its picture.
export interface ChartSeries {
  readonly id: string;
  /** The series' name, in the legend and the table header. */
  readonly label: string;
  /** The samples, oldest first; `null` is a gap. */
  readonly values: readonly (number | null)[];
}

export interface ChartTableText {
  /** "Show as table" / "Show as chart". */
  readonly showTable: string;
  readonly showChart: string;
  /** The first column's header ("Time"). */
  readonly timeHeader: string;
  /** The time of sample `index`, as the caller writes it ("1m 30s ago"). */
  readonly rowLabel: (index: number) => string;
}

interface ChartTableProps {
  readonly series: readonly ChartSeries[];
  readonly table: ChartTableText;
  /** A table value, formatted for the locale. */
  readonly formatValue: (value: number) => string;
  readonly nullText?: string;
}

/** The numbers of a chart as a table, one row per sample. `nullText` stands in a cell with no value (a bar chart says "not measured"). */
export function ChartTable({ series, table, formatValue, nullText }: ChartTableProps) {
  const count = series[0]?.values.length ?? 0;
  return (
    <div className="max-h-(--ib-chart-h) overflow-auto rounded-lg border border-line">
      <table className="w-full border-separate border-spacing-0 text-left text-xs">
        <thead>
          <tr>
            <th scope="col" className="sticky top-0 h-(--ib-row-head) border-b border-line bg-panel px-3 font-normal text-fg-3">
              {table.timeHeader}
            </th>
            {series.map((entry) => (
              <th key={entry.id} scope="col" className="sticky top-0 h-(--ib-row-head) border-b border-line bg-panel px-3 text-right font-normal text-fg-3">
                {entry.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: count }, (_, index) => (
            <tr key={index} className="hover:bg-hover">
              <th scope="row" className="h-7 border-b border-line px-3 text-left font-normal text-fg-2">
                {table.rowLabel(index)}
              </th>
              {series.map((entry) => {
                const value = entry.values[index];
                return (
                  <td key={entry.id} className="border-b border-line px-3 text-right tabular-nums">
                    {value === null || value === undefined ? (nullText ?? null) : formatValue(value)}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
