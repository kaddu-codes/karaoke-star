# Packs a build made by packaging/fedora/build.sh: rpmbuild works out the
# libraries it needs (SDL 3, FFmpeg) from the binary.
%global debug_package %{nil}

Name:           karaoke-star
Version:        %{ks_version}
Release:        1%{?dist}
Summary:        A lightweight karaoke game that plays UltraStar songs
License:        LicenseRef-Proprietary AND OFL-1.1

%description
Karaoke Star plays UltraStar songs: notes, lyrics and video in time with
the music, scored from up to four microphones. It works with a controller
alone. H.264 and AAC need the full FFmpeg from RPM Fusion.

%install
cp -a %{ks_staging}/. %{buildroot}/

%files
%{_bindir}/karaoke-star
%{_datadir}/applications/karaoke-star.desktop
%{_datadir}/icons/hicolor/*/apps/karaoke-star.*
%license %{_datadir}/licenses/karaoke-star
