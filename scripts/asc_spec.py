import gzip
import hashlib
import io
import json
import urllib.request
import zipfile

SPEC_URL = "https://developer.apple.com/sample-code/app-store-connect/app-store-connect-openapi-specification.zip"
MEMBER = "openapi.oas.json"


def read_pinned(path):
    with gzip.open(path, "rb") as f:
        return f.read()


def write_pinned(path, data):
    with open(path, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, compresslevel=9, mtime=0) as f:
            f.write(data)


def download(url=SPEC_URL):
    request = urllib.request.Request(url, headers={"User-Agent": "api-drift"})
    last = None
    for _ in range(3):
        try:
            with urllib.request.urlopen(request, timeout=120) as response:
                archive = zipfile.ZipFile(io.BytesIO(response.read()))
            return archive.read(MEMBER)
        except Exception as error:
            last = error
    raise SystemExit(f"could not download the App Store Connect spec from {url}: {last}")


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def version_of(data):
    return json.loads(data)["info"]["version"]


def read_version_file(path):
    lines = open(path).read().split()
    return lines[0], lines[1].removeprefix("sha256:")
