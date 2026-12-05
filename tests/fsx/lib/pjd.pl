#!/usr/bin/perl
# pjd.pl BASELINE.log ACOLA.log KNOWN: compares `prove -rv` logs of pjdfstest, run in a plain
# directory in acola's kind of user namespace (the baseline) and through acola. A test that
# passes in the baseline and fails or is missing through acola is a regression, unless KNOWN
# lists it (pjdfstest-known.txt). Exits 1 on a regression.
use strict;
use warnings;
@ARGV == 3 or die "usage: pjd.pl BASELINE.log ACOLA.log KNOWN\n";
sub results { # FILE#NUM => 1 (ok) or 0
	my ($t, %r) = ('');
	open my $f, '<', $_[0] or die "$_[0]: $!\n";
	while (<$f>) {
		if (m{^/\S*/tests/(\S+\.t) \.\.}) { $t = $1; next }
		$r{"$t#$2"} = $1 eq 'ok' ? 1 : 0 if $t && /^(not ok|ok) (\d+)/;
	}
	return \%r;
}
my ($base, $acola) = (results($ARGV[0]), results($ARGV[1]));
my (%known, %exclude);
open my $k, '<', $ARGV[2] or die "$ARGV[2]: $!\n";
while (<$k>) {
	s/#.*//;
	my ($t, @n) = split;
	next unless defined $t;
	if ($t eq 'exclude') { $exclude{$_} = 1 for @n } else { $known{"$t#$_"} = 1 for @n }
}
my (@regressed, @fixed, %count);
for my $id (sort keys %$base) {
	next if $exclude{(split /#/, $id)[0]};
	my $a = $acola->{$id};
	$count{all}++;
	if ($base->{$id} && !$a) {
		$known{$id} ? $count{known}++ : push @regressed, $id . (defined $a ? '' : ' (missing)');
	} elsif ($known{$id} && $a) {
		push @fixed, $id;
	}
	$count{ok}++ if $a;
}
die "no pjdfstest results in $ARGV[0]\n" unless $count{all};
printf "  %d compared, %d pass through acola, %d known failures (FSX.md L2)\n",
	$count{all}, $count{ok} // 0, $count{known} // 0;
print "  known failure now passes: $_\n" for @fixed;
print "  regression: $_\n" for @regressed;
exit(@regressed ? 1 : 0);
