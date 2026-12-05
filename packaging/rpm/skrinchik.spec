# Built by packaging/build-rpm.sh from an already compiled program.
%global debug_package %{nil}
%global __strip /bin/true

Name:           skrinchik
Version:        %{app_version}
Release:        1%{?dist}
Summary:        Screenshot beautifier: backgrounds, annotations and text recognition
License:        GPL-3.0-or-later
URL:            https://github.com/alexeylovchikov/skrinchik

%description
Skrinchik puts a screenshot or any other picture on a background, lets you
crop, cut and annotate it, reads the text in it and saves the result or
copies it to the clipboard. It also renders a piece of code as a picture.
Language models for text recognition are not in the package: the program
downloads the ones you ask for.

%install
install -Dm755 %{src}/skrinchik %{buildroot}%{_bindir}/skrinchik
install -Dm644 %{src}/skrinchik.desktop %{buildroot}%{_datadir}/applications/skrinchik.desktop
install -Dm644 %{src}/skrinchik-256.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/skrinchik.png
install -Dm644 %{src}/skrinchik.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/skrinchik.svg
install -Dm644 %{src}/LICENSE %{buildroot}%{_defaultlicensedir}/%{name}/LICENSE
install -Dm644 %{src}/THIRD-PARTY-NOTICES.md %{buildroot}%{_defaultlicensedir}/%{name}/THIRD-PARTY-NOTICES.md

%files
%license %{_defaultlicensedir}/%{name}
%{_bindir}/skrinchik
%{_datadir}/applications/skrinchik.desktop
%{_datadir}/icons/hicolor/256x256/apps/skrinchik.png
%{_datadir}/icons/hicolor/scalable/apps/skrinchik.svg

%post
touch --no-create %{_datadir}/icons/hicolor >/dev/null 2>&1 || :
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :

%postun
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :

%posttrans
gtk-update-icon-cache %{_datadir}/icons/hicolor >/dev/null 2>&1 || :
