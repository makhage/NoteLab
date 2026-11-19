#!/usr/bin/env python3
"""Package built native app + stdio MCP executables without replacing existing bundles."""
import argparse
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
from bundle_notices import collect

root = Path(__file__).resolve().parents[1]
# Appshell slice: the app icon, drawn in code (src/desktop_app_icon_draw.rs)
# and built with iconutil by the opt-in write_app_icon test.
ICON = root/'scripts/icon/AppIcon.icns'


def bundle_info():
    """The bundle's Info.plist."""
    return {'CFBundleName':'Note Lab', 'CFBundleDisplayName':'Note Lab',
        'CFBundleIdentifier':'local.notelab.app', 'CFBundleExecutable':'note-lab',
        'CFBundlePackageType':'APPL', 'CFBundleShortVersionString':'0.1.0',
        'CFBundleVersion':'1', 'LSMinimumSystemVersion':'12.0',
        'NSHighResolutionCapable':True, 'LSApplicationCategoryType':'public.app-category.productivity',
        # Appshell slice: Contents/Resources/AppIcon.icns.
        'CFBundleIconFile': 'AppIcon', 'CFBundleIconName': 'AppIcon',
        # Shell slice: notelab:// links, and Markdown files from Finder's
        # Open With (Note Lab is an editor, never the default owner).
        'CFBundleURLTypes': [{'CFBundleURLName': 'local.notelab.app.link',
                              'CFBundleURLSchemes': ['notelab'],
                              'CFBundleTypeRole': 'Editor'}],
        'CFBundleDocumentTypes': [{'CFBundleTypeName': 'Markdown document',
                                   'CFBundleTypeRole': 'Editor',
                                   'LSHandlerRank': 'Alternate',
                                   'LSItemContentTypes': ['net.daringfireball.markdown'],
                                   'CFBundleTypeExtensions': ['md', 'markdown', 'mdown', 'mkd']}],
        'UTImportedTypeDeclarations': [{'UTTypeIdentifier': 'net.daringfireball.markdown',
                                        'UTTypeDescription': 'Markdown document',
                                        'UTTypeConformsTo': ['public.plain-text'],
                                        'UTTypeTagSpecification': {
                                            'public.filename-extension': ['md', 'markdown', 'mdown', 'mkd'],
                                            'public.mime-type': ['text/markdown']}}]}


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--release', action='store_true')
    p.add_argument('--output', type=Path, default=root/'artifacts/Note Lab.app',
                   help='New .app destination inside the project artifacts folder')
    a = p.parse_args()
    profile = 'release' if a.release else 'debug'
    # Shell slice: the command line (note-lab-cli) ships beside the MCP server.
    binaries = {name: root/'.cargo/target'/profile/name
                for name in ['note-lab', 'note-lab-mcp', 'note-lab-cli']}
    if not root.is_dir() or not all(path.is_file() for path in binaries.values()):
        raise SystemExit('Project or executables unavailable. Build with --features desktop,mcp --bins first.')
    if not ICON.is_file():
        raise SystemExit('The app icon is missing: scripts/icon/AppIcon.icns')
    output = a.output.absolute()
    if (output.is_symlink() or output.suffix != '.app'
            or not output.resolve().is_relative_to((root/'artifacts').resolve())):
        raise SystemExit('Choose a new .app destination inside the project artifacts folder')
    if output.exists():
        raise SystemExit('Existing bundle kept. Choose a new --output path.')
    output.parent.mkdir(parents=True, exist_ok=True)
    output.mkdir()
    macos = output/'Contents/MacOS'
    resources = output/'Contents/Resources'
    macos.mkdir(parents=True)
    resources.mkdir()
    dependencies = {}
    for name, source in binaries.items():
        target = macos/name
        shutil.copy2(source, target)
        target.chmod(0o755)
        deps = subprocess.check_output(['otool', '-L', str(target)], text=True)
        dependencies[name] = deps.splitlines()[1:]
        for line in dependencies[name]:
            dependency = line.strip().split(' (')[0]
            if not dependency.startswith(('/System/Library/', '/usr/lib/')):
                raise SystemExit(f'Bundle needs an external library: {dependency}')
        subprocess.run(['codesign', '--force', '--sign', '-', str(target)], check=True)
    shutil.copy2(root/'LICENSE', resources/'LICENSE.txt')
    shutil.copyfile(ICON, resources/'AppIcon.icns')
    inventory = collect(root, resources/'Third-party notices')
    (resources/'Getting started.txt').write_text(
        'Note Lab\n\nOpen the app to choose an existing Markdown notebook or create a new one.\n'
        'Example notes are built in and copied only when selected during creation.\n'
        'Your notebook stays in the folder you choose; it is not stored inside this app.\n\n'
        'The stdio MCP server is Contents/MacOS/note-lab-mcp. Pass an existing notebook folder\n'
        'as its argument. It does not require a model API key or a network listener.\n'
        'Use --allow-write only when you want revision-checked note replacement enabled.\n'
        'No MCP client configuration is installed automatically.\n\n'
        'The command line is Contents/MacOS/note-lab-cli. Run it with --help; it reads and\n'
        'changes one notebook through the same revision-checked writes as the app.\n\n'
        'notelab:// links and Markdown files (Open With) are handled by the app.\n\n'
        'Our original source is MIT licensed. Dependency declarations and available license\n'
        'texts are retained in Third-party notices.\n')
    (output/'Contents/Info.plist').write_bytes(plistlib.dumps(bundle_info()))
    (resources/'build-dependencies.json').write_text(json.dumps(dependencies, indent=2)+'\n')
    subprocess.run(['codesign', '--force', '--sign', '-', str(output)], check=True)
    print(output)
    print(f"Retained notices for {len(inventory['packages'])} reachable dependencies (including build tools).")


if __name__ == '__main__':
    main()
