# The programs are made already, by regular.sh in /tmp/all; this only sorts them.
Name: ppl
Version: %{ppl_version}
Release: 1
Summary: Compiler, library and documents of the programming language PPL
License: MIT
Requires: gcc glibc-devel
Recommends: sqlite-devel

%description
PPL, the Phyre Programming Language, reads like PHP and compiles to native programs. This
is its compiler with the library, the plugins for SQL, HTML, CSS and others, and the book.

%package -n pide
Summary: IDE for the programming language PPL
Requires: ppl = %{version}-%{release} SDL3 git-core

%description -n pide
Edits, builds and runs programs in PPL, with designers for windows and HTML.

%package -n ocak
Summary: Web server for sites written in PPL
Requires: ppl
%{?systemd_requires}

%description -n ocak
Serves sites in PPL, files, FastCGI and CGI, for one user or for many on one computer.

%package -n ocak-conf
Summary: Settings of the web server ocak in a window
Requires: SDL3 openssh-clients

%description -n ocak-conf
Shows an ocak on this computer or on a server, and changes its configuration.

%package -n mdview
Summary: Viewer for Markdown files
Requires: SDL3

%description -n mdview
Shows Markdown files in a window.

%install
cp -R /tmp/all/. %{buildroot}/

%post -n ocak
systemd-sysusers ocak.conf || :
%systemd_post ocak.service

%preun -n ocak
%systemd_preun ocak.service

%postun -n ocak
%systemd_postun ocak.service

%files
%{_bindir}/pplc
%{_bindir}/ppl-*
%{_libexecdir}/pplc
%exclude %{_libexecdir}/pplc/dsl/ui-view
%exclude %{_libexecdir}/pplc/dsl/html-view
%{_datadir}/ppl
%{_docdir}/ppl

%files -n pide
%{_bindir}/pide
%{_libexecdir}/pplc/dsl/ui-view
%{_libexecdir}/pplc/dsl/html-view
%{_datadir}/applications/org.ppl.pide.desktop
%{_datadir}/icons/hicolor/scalable/apps/org.ppl.pide.svg

%files -n ocak
%{_bindir}/ocak
%{_bindir}/ocakctl
%{_unitdir}/ocak.service
%{_sysusersdir}/ocak.conf
%dir %{_sysconfdir}/ocak
%dir %{_sysconfdir}/ocak/groups

%files -n ocak-conf
%{_bindir}/ocak-conf
%{_datadir}/applications/org.ppl.ocak-conf.desktop

%files -n mdview
%{_bindir}/mdview
%{_datadir}/applications/org.ppl.mdview.desktop
%{_datadir}/icons/hicolor/scalable/apps/org.ppl.mdview.svg
