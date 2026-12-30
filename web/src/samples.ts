// The schemas of this repository, with sample data: examples/ and formats/. The samples of a
// format are the test cases in its TDML file; an example without one has data files.

// The build copies these files. Each path leads to the URL of the copy.
const copies = import.meta.glob<string>(['../../{examples/*,formats/*/*}/*', '!**/*.{gz,xml}'], {
  query: '?url&no-inline',
  import: 'default',
  eager: true,
});
// Some servers, such as Vite, let the browser unpack .gz files. A data URL avoids that.
const inline = import.meta.glob<string>('../../formats/*/*/*.gz', { query: '?url&inline', import: 'default', eager: true });

const urls = new Map(
  Object.entries({ ...copies, ...inline }).map(([path, url]) => [path.replace('../../', ''), url]),
);

export interface Format {
  /** Such as media/wav. */
  id: string;
  category: string;
  name: string;
  directory: string;
}

export interface Sample {
  name: string;
  /** The path of the main schema file. */
  schema: string;
  /** The root element; empty for the first global element. */
  root: string;
  /** Whether the data must cause an error. */
  isInvalid: boolean;
  read(): Promise<Uint8Array<ArrayBuffer>>;
}

export const formats: Format[] = [...urls.keys()]
  .filter((path) => path.endsWith('.dfdl.xsd'))
  .map((path) => {
    const directory = path.slice(0, path.lastIndexOf('/'));
    const id = directory.replace('formats/', '');
    const [category, name] = id.split('/') as [string, string];
    return { id, category, name, directory };
  });

export async function samplesOf({ directory, name }: Format): Promise<Sample[]> {
  const tdml = `${directory}/${name}.tdml`;
  if (!urls.has(tdml)) {
    const files = [...urls.keys()].filter((path) => path.startsWith(`${directory}/`) && !path.endsWith('.xsd'));
    return files.map((path) => ({
      name: path.slice(directory.length + 1),
      schema: `${directory}/${name}.dfdl.xsd`,
      root: '',
      isInvalid: false,
      read: () => readBytes(path),
    }));
  }
  const suite = new DOMParser().parseFromString(await readText(tdml), 'application/xml');
  return elements(suite, 'parserTestCase').map((test) => ({
    name: test.getAttribute('name')!,
    schema: `${directory}/${test.getAttribute('model')}`,
    root: test.getAttribute('root') ?? '',
    isInvalid: elements(test, 'errors').length > 0,
    async read() {
      const parts = elements(test, 'documentPart').map((part) => {
        const text = part.textContent.trim();
        if (part.getAttribute('type') === 'file') return readBytes(`${directory}/${text}`);
        return Uint8Array.fromHex(text.replace(/\s/g, ''));
      });
      return new Uint8Array(await new Blob(await Promise.all(parts)).arrayBuffer());
    },
  }));
}

/** Reads a schema and the schemas of this repository that it includes: file name and text. */
export async function readSchemas(path: string, files = new Map<string, string>()): Promise<Map<string, string>> {
  const text = await readText(path);
  files.set(path.slice(path.lastIndexOf('/') + 1), text);
  const schema = new DOMParser().parseFromString(text, 'application/xml');
  for (const include of [...elements(schema, 'include'), ...elements(schema, 'import')]) {
    const location = new URL(include.getAttribute('schemaLocation') ?? '', `file:///${path}`).pathname.slice(1);
    // The processor has Daffodil's format definitions.
    if (urls.has(location) && !files.has(location.slice(location.lastIndexOf('/') + 1))) await readSchemas(location, files);
  }
  return files;
}

const elements = (parent: Document | Element, name: string) => [...parent.getElementsByTagNameNS('*', name)];

async function read(path: string): Promise<Response> {
  const url = urls.get(path);
  if (!url) throw new Error(`There is no file ${path}`);
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${path} could not be loaded (${response.status})`);
  return response;
}

const readText = async (path: string) => (await read(path)).text();
const readBytes = async (path: string) => new Uint8Array(await (await read(path)).arrayBuffer());
