#!/usr/bin/perl
# manifest.pl DIR: one line per entry below DIR, sorted by path:
#   path type perm size sha1 nlink inode-group mtime target
# inode-group is the first path (in sort order) of the file's inode, so hard links compare
# between trees. Skips .acola and the harness's .fsx.
use strict;
use warnings;
use File::Find;
use Digest::SHA;
use Time::HiRes ();
my $root = shift or die "usage: manifest.pl DIR\n";
chdir $root or die "$root: $!\n";
my (%first, @out);
find({ no_chdir => 1, wanted => sub {
	my $p = $File::Find::name;
	return if $p eq '.';
	$p =~ s{^\./}{};
	if ($p =~ m{^\.(acola|fsx)(/|$)}) { $File::Find::prune = 1 if -d $p; return }
	my @s = Time::HiRes::lstat($p) or die "$p: $!\n";
	my $type = -l _ ? 'l' : -d _ ? 'd' : -f _ ? 'f' : '?';
	my ($perm, $size, $sha, $nlink, $group, $target) = (sprintf('%04o', $s[2] & 07777), '-', '-', $s[3], '-', '-');
	if ($type eq 'f') {
		($size, $sha, $group) = ($s[7], Digest::SHA->new(1)->addfile($p)->hexdigest, "$s[0]:$s[1]");
		$first{$group} = $p if !defined $first{$group} || $p lt $first{$group};
	}
	($perm, $target) = ('-', readlink $p) if $type eq 'l';
	$nlink = '-' if $type eq 'd';
	push @out, [$p, $type, $perm, $size, $sha, $nlink, $group, sprintf('%.6f', $s[9]), $target];
}}, '.');
for my $r (sort { $a->[0] cmp $b->[0] } @out) {
	$r->[6] = $first{$r->[6]} if $r->[6] ne '-';
	print join(' ', @$r), "\n";
}
